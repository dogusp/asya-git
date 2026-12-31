//! The watch as others see it: started for a repository, asked for the next event, held back during operations of our own.

use std::{
    io,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use asya_for_git_model::RepoPath;
use tokio::{
    task::{JoinHandle, spawn_blocking},
    time::timeout_at,
};

use crate::{
    calm::Calm,
    event::{Changes, Event, Reach, Why},
    eyes::{Eyes, Looked},
    place::Layout,
    shared::{Hold, News, Shared, Step},
};

/// Says whether `git` ignores a path of the working tree; true for a folder. It is asked often and from the watcher's own thread, so it answers
/// from memory and at once. A folder in which `git` follows a file is not ignored, whatever the rules say of it.
pub type Ignores = Arc<dyn Fn(&RepoPath, bool) -> bool + Send + Sync>;

/// How calm the events are, and how much is watched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// An event comes this long after the last change.
    pub quiet: Duration,
    /// Or this long after the first one, when they don't stop.
    pub most: Duration,
    /// When they go on and on, the time between events doubles up to this.
    pub storm: Duration,
    /// The time between two [`Event::Poll`].
    pub poll: Duration,
    /// How many folders are watched at most, where every folder needs a watch. None: a quarter of what the user has, and never more than 16 384.
    pub most_folders: Option<usize>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            quiet: Duration::from_millis(250),
            most: Duration::from_secs(2),
            storm: Duration::from_secs(15),
            poll: Duration::from_secs(20),
            most_folders: None,
        }
    }
}

/// Why nothing can be watched. That the system watches too little is none: then there is [`Event::Poll`].
#[derive(Debug, thiserror::Error)]
pub enum StartError {
    /// One of the folders is not there.
    #[error("the folder of the repository is not there")]
    NotThere,
    /// One of them can't be looked at.
    #[error("the folder of the repository can't be read: {0}")]
    Unreadable(io::Error),
    /// The runtime is ending.
    #[error("the app is closing")]
    Ending,
}

/// Steers a watch. Clones steer the same one.
#[derive(Clone)]
pub struct Watch(Arc<Shared>);

/// The events of a watch. Dropping it ends the watch: the system's watcher goes, and a walk through folders that is still going on stops.
pub struct Events {
    shared: Arc<Shared>,
    eyes: Arc<Mutex<Eyes>>,
    /// What is being looked at now. It is kept here, so that news are followed once even if whoever waits for them gives up.
    running: Option<Running>,
    poll: Duration,
    /// When the next look is due, while not everything is watched.
    next_poll: Option<Instant>,
    /// What was told of it last.
    reach: Reach,
    is_reach_told: bool,
    is_over: bool,
}

struct Running {
    looked: JoinHandle<Looked>,
    /// Whether it is only time to look.
    is_poll: bool,
}

/// Starts to watch a repository. When this returns everything is watched, so whoever reads the repository after it misses nothing.
///
/// # Errors
///
/// If one of the folders is not there.
pub async fn start(layout: Layout, ignores: Ignores, options: Options) -> Result<(Watch, Events), StartError> {
    let shared = Arc::new(Shared::new(Calm::new(options.quiet, options.most, options.storm)));
    // Whoever does not wait for the end wants no walk through all folders either.
    let mut unwanted = EndOnDrop(Some(Arc::clone(&shared)));
    let eyes = spawn_blocking({
        let shared = Arc::clone(&shared);
        move || {
            let eyes = Eyes::open(layout.real()?, shared, ignores, options.most_folders);
            // It may have gone while it was looked at.
            if eyes.is_gone() { Err(io::Error::from(io::ErrorKind::NotFound)) } else { Ok(eyes) }
        }
    })
    .await
    .map_err(|_| StartError::Ending)?
    .map_err(|error| match error.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => StartError::NotThere,
        _ => StartError::Unreadable(error),
    })?;
    unwanted.0 = None;
    let reach = eyes.reach().clone();
    let events = Events {
        shared: Arc::clone(&shared),
        eyes: Arc::new(Mutex::new(eyes)),
        running: None,
        poll: options.poll,
        next_poll: (reach != Reach::Whole).then(|| Instant::now() + options.poll),
        is_reach_told: reach == Reach::Whole,
        reach,
        is_over: false,
    };
    Ok((Watch(shared), events))
}

struct EndOnDrop(Option<Arc<Shared>>);

impl Drop for EndOnDrop {
    fn drop(&mut self) {
        if let Some(shared) = &self.0 {
            shared.end();
        }
    }
}

impl Watch {
    /// Holds the events back as long as the result is there, for an operation of our own. All that changed meanwhile is one event after it.
    pub fn hold(&self) -> Hold {
        Hold::new(Arc::clone(&self.0))
    }

    /// The function that says what is ignored gives other answers from now on.
    ///
    /// [`Changes::WORKING_TREE`] follows: what was ignored until now was not told.
    pub fn rules_changed(&self) {
        self.0.rules_changed();
    }

    /// Whether the user sees the window. While not, no [`Event::Poll`] comes; one that is due comes as soon as it is seen again.
    pub fn set_seen(&self, is_seen: bool) {
        self.0.set_seen(is_seen);
    }
}

impl Events {
    /// Waits for the next event. None after [`Event::Gone`].
    ///
    /// Nothing is lost if this is dropped while it waits.
    pub async fn next(&mut self) -> Option<Event> {
        loop {
            if self.is_over {
                return None;
            }
            if !self.is_reach_told {
                self.is_reach_told = true;
                return Some(Event::Reach(self.reach.clone()));
            }
            let Some(running) = &mut self.running else {
                match self.shared.step(Instant::now(), self.next_poll) {
                    Step::Wait(Some(until)) => {
                        // Either way the time is looked at again.
                        let _ = timeout_at(until.into(), self.shared.bell.notified()).await;
                    }
                    Step::Wait(None) => self.shared.bell.notified().await,
                    Step::Poll => self.look(News::default(), true),
                    Step::Tell(news) => self.look(news, false),
                }
                continue;
            };
            let is_poll = running.is_poll;
            let looked = (&mut running.looked).await;
            self.running = None;
            let (changes, reach) = match looked {
                Ok(Looked::There { changes, reach }) => (changes, reach),
                Ok(Looked::Gone) => {
                    self.is_over = true;
                    return Some(Event::Gone);
                }
                Err(error) if error.is_panic() => (Changes::ALL, Reach::Nothing(Why::System("the watch failed".to_owned()))),
                // The runtime is ending.
                Err(_) => {
                    self.is_over = true;
                    return None;
                }
            };
            self.note(reach);
            if is_poll {
                self.next_poll = self.next_poll.map(|_| Instant::now() + self.poll);
            }
            if !changes.is_empty() {
                return Some(Event::Changed(changes));
            }
            if is_poll {
                return Some(Event::Poll);
            }
        }
    }

    /// Follows the news where it may wait for the disk.
    fn look(&mut self, news: News, is_poll: bool) {
        let eyes = Arc::clone(&self.eyes);
        let looked = spawn_blocking(move || lock(&eyes).safely(|eyes| eyes.look(&news)));
        self.running = Some(Running { looked, is_poll });
    }

    fn note(&mut self, reach: Reach) {
        if self.reach == reach {
            return;
        }
        self.next_poll = match reach {
            Reach::Whole => None,
            _ => self.next_poll.or_else(|| Some(Instant::now() + self.poll)),
        };
        self.reach = reach;
        self.is_reach_told = false;
    }
}

impl Drop for Events {
    fn drop(&mut self) {
        self.shared.end();
    }
}

fn lock(eyes: &Mutex<Eyes>) -> std::sync::MutexGuard<'_, Eyes> {
    eyes.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tokio::time::timeout;

    use super::*;

    const AT_ONCE: Options =
        Options { quiet: Duration::ZERO, most: Duration::ZERO, storm: Duration::ZERO, poll: Duration::from_secs(20), most_folders: None };

    async fn begin(root: &std::path::Path) -> Events {
        fs::create_dir_all(root.join(".git/refs")).unwrap();
        let layout = Layout { worktree: Some(root.to_owned()), git_dir: root.join(".git"), common_dir: root.join(".git") };
        start(layout, Arc::new(|_: &RepoPath, _: bool| false), AT_ONCE).await.unwrap().1
    }

    #[tokio::test]
    async fn news_are_followed_once_even_if_nobody_waits_to_the_end() {
        let root = tempfile::tempdir().unwrap();
        let mut events = begin(root.path()).await;
        events.shared.hear(News { failure: Some("no more".to_owned()), ..News::default() });
        // Given up while it is being looked at. A failure that counts twice ends the watch.
        let event = match timeout(Duration::ZERO, events.next()).await {
            Ok(event) => event,
            Err(_) => events.next().await,
        };
        assert_eq!(event, Some(Event::Changed(Changes::ALL)));
        assert!(events.running.is_none() && events.is_reach_told);
        assert!(!matches!(events.reach, Reach::Nothing(_)));
    }

    #[tokio::test]
    async fn a_look_that_panics_leaves_the_time_to_look() {
        let root = tempfile::tempdir().unwrap();
        let mut events = begin(root.path()).await;
        let looked = spawn_blocking(|| -> Looked { panic!("on purpose") });
        events.running = Some(Running { looked, is_poll: false });
        assert_eq!(events.next().await, Some(Event::Changed(Changes::ALL)));
        assert!(matches!(events.next().await, Some(Event::Reach(Reach::Nothing(Why::System(_))))));
        assert!(events.next_poll.is_some() && !events.is_over);
    }
}
