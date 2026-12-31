//! What the system's watcher, whoever waits for events and whoever holds them back have in common.

use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Instant,
};

use tokio::sync::Notify;

use crate::{calm::Calm, event::Changes};

/// More folders than this that came or went at once are not looked at one by one: all is looked at anew.
const FOLDERS_MOST: usize = 4_096;

/// What was heard and is not told yet.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "each was heard or not, whatever the others are")]
pub(crate) struct News {
    pub(crate) changes: Changes,
    /// Folders that came.
    pub(crate) new_folders: Vec<PathBuf>,
    /// What went away, maybe a folder.
    pub(crate) gone: Vec<PathBuf>,
    /// What is ignored may be something else.
    pub(crate) are_rules_new: bool,
    /// One of the repository's own folders went away or was replaced.
    pub(crate) is_root_touched: bool,
    /// The system left something out.
    pub(crate) is_incomplete: bool,
    /// The system's watcher failed, in its words.
    pub(crate) failure: Option<String>,
}

impl News {
    pub(crate) fn add(&mut self, other: Self) {
        self.changes |= other.changes;
        self.new_folders.extend(other.new_folders);
        self.gone.extend(other.gone);
        if self.new_folders.len() + self.gone.len() > FOLDERS_MOST {
            self.new_folders.clear();
            self.gone.clear();
            self.is_incomplete = true;
        }
        self.are_rules_new |= other.are_rules_new;
        self.is_root_touched |= other.is_root_touched;
        self.is_incomplete |= other.is_incomplete;
        self.failure = other.failure.or(self.failure.take());
    }
}

pub(crate) struct Shared {
    pending: Mutex<Pending>,
    /// Rung when whoever waits has to look at the time again.
    pub(crate) bell: Notify,
    /// Grows each time the answers about ignored files are other ones.
    rules: AtomicU64,
    is_over: AtomicBool,
}

struct Pending {
    news: News,
    calm: Calm,
    /// How many hold the events back.
    holds: usize,
    is_seen: bool,
}

/// What is to be done now.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// Nothing until then, or until the bell rings.
    Wait(Option<Instant>),
    /// These are to be told.
    Tell(News),
    /// Time to say that it is time to look.
    Poll,
}

impl Shared {
    pub(crate) fn new(calm: Calm) -> Self {
        Self {
            pending: Mutex::new(Pending { news: News::default(), calm, holds: 0, is_seen: true }),
            bell: Notify::new(),
            rules: AtomicU64::new(0),
            is_over: AtomicBool::new(false),
        }
    }

    fn pending(&self) -> MutexGuard<'_, Pending> {
        // Nothing is ever left half done in there.
        self.pending.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn hear(&self, news: News) {
        let is_first = {
            let mut pending = self.pending();
            pending.news.add(news);
            pending.calm.changed(Instant::now())
        };
        // Whoever waits knows a time already, and looks at it again when it comes.
        if is_first {
            self.bell.notify_one();
        }
    }

    /// `poll`: when the next look is due.
    pub(crate) fn step(&self, now: Instant, poll: Option<Instant>) -> Step {
        let mut pending = self.pending();
        if pending.holds > 0 {
            return Step::Wait(None);
        }
        let due = pending.calm.due();
        if due.is_some_and(|due| due <= now) {
            pending.calm.told(now);
            return Step::Tell(std::mem::take(&mut pending.news));
        }
        let poll = poll.filter(|_| pending.is_seen);
        if poll.is_some_and(|poll| poll <= now) {
            return Step::Poll;
        }
        Step::Wait(due.into_iter().chain(poll).min())
    }

    pub(crate) fn rules(&self) -> u64 {
        self.rules.load(Ordering::Acquire)
    }

    pub(crate) fn rules_changed(&self) {
        self.rules.fetch_add(1, Ordering::AcqRel);
        self.hear(News { are_rules_new: true, ..News::default() });
    }

    pub(crate) fn set_seen(&self, is_seen: bool) {
        self.pending().is_seen = is_seen;
        self.bell.notify_one();
    }

    /// Nobody listens any more: whoever walks through folders can stop.
    pub(crate) fn end(&self) {
        self.is_over.store(true, Ordering::Release);
    }

    pub(crate) fn is_over(&self) -> bool {
        self.is_over.load(Ordering::Acquire)
    }
}

/// Holds the events back, for an operation of our own that changes many things. When the last one is dropped, all that changed meanwhile is one
/// event.
#[must_use = "events are held back only as long as this is there"]
pub struct Hold(Arc<Shared>);

impl Hold {
    pub(crate) fn new(shared: Arc<Shared>) -> Self {
        shared.pending().holds += 1;
        Self(shared)
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        {
            let mut pending = self.0.pending();
            pending.holds -= 1;
            if pending.holds == 0 {
                pending.calm.restart(Instant::now());
            }
        }
        self.0.bell.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    const QUIET: Duration = Duration::from_millis(200);

    fn shared() -> Arc<Shared> {
        Arc::new(Shared::new(Calm::new(QUIET, Duration::from_secs(2), Duration::from_secs(10))))
    }

    fn news(changes: Changes) -> News {
        News { changes, ..News::default() }
    }

    fn later() -> Instant {
        Instant::now() + QUIET * 2
    }

    #[test]
    fn what_was_heard_is_told_once() {
        let shared = shared();
        assert_eq!(shared.step(later(), None), Step::Wait(None));
        shared.hear(news(Changes::INDEX));
        shared.hear(news(Changes::REFS));
        assert!(matches!(shared.step(Instant::now(), None), Step::Wait(Some(_))));
        assert_eq!(shared.step(later(), None), Step::Tell(news(Changes::INDEX | Changes::REFS)));
        assert_eq!(shared.step(later(), None), Step::Wait(None));
    }

    #[test]
    fn nothing_is_told_while_somebody_holds() {
        let shared = shared();
        let (one, two) = (Hold::new(Arc::clone(&shared)), Hold::new(Arc::clone(&shared)));
        shared.hear(news(Changes::INDEX));
        let past = Some(Instant::now());
        assert_eq!(shared.step(later(), past), Step::Wait(None));
        drop(one);
        shared.hear(news(Changes::HEAD));
        assert_eq!(shared.step(later(), past), Step::Wait(None));
        drop(two);
        assert!(matches!(shared.step(Instant::now(), None), Step::Wait(Some(_))), "the system may still have something to say");
        assert_eq!(shared.step(later(), None), Step::Tell(news(Changes::INDEX | Changes::HEAD)));
    }

    #[test]
    fn a_hold_without_changes_gives_no_event() {
        let shared = shared();
        drop(Hold::new(Arc::clone(&shared)));
        assert_eq!(shared.step(later(), None), Step::Wait(None));
    }

    #[test]
    fn nobody_is_told_to_look_while_the_window_is_not_seen() {
        let shared = shared();
        let now = Instant::now();
        let soon = now + Duration::from_secs(9);
        assert_eq!(shared.step(now, Some(soon)), Step::Wait(Some(soon)));
        assert_eq!(shared.step(now, Some(now)), Step::Poll);
        shared.set_seen(false);
        assert_eq!(shared.step(now, Some(now)), Step::Wait(None));
        shared.set_seen(true);
        assert_eq!(shared.step(now, Some(now)), Step::Poll);
    }

    #[test]
    fn too_many_folders_are_looked_at_anew() {
        let mut all = News::default();
        for number in 0..=FOLDERS_MOST {
            all.add(News { new_folders: vec![number.to_string().into()], ..News::default() });
        }
        assert!(all.is_incomplete && all.new_folders.is_empty());
    }
}
