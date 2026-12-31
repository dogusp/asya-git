//! The two documents in memory, and the thread that writes them.

use std::{
    io,
    path::Path,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread::JoinHandle,
    time::Instant,
};

use tokio::sync::{oneshot, watch};

use crate::{
    disk::{Disk, RealDisk},
    file::{Found, PaperFile},
    notice::{Notice, Trouble, Unsaved},
    settings::Settings,
    state::State,
    tray::{Pace, Tray},
};

/// The settings and the state. Reading and changing them never waits for the disk.
///
/// While another running app has a file, or it can't be read, it is looked at again now and then. What came to stand in it then takes the place of
/// what is here if nobody changed anything here; otherwise the file stays as it is, and [`Store::unsaved`] tells of it.
///
/// Dropping it writes what is not written yet and waits for that, so it is dropped where waiting is allowed; [`Store::settle`] before it says
/// whether all went well.
pub struct Store {
    shared: Arc<Shared>,
    writer: Option<JoinHandle<()>>,
}

/// A store, and what the user has to be told about its files.
pub struct Opened {
    /// The store.
    pub store: Store,
    /// What was found.
    pub notices: Vec<Notice>,
}

/// The system gave no thread for writing.
#[derive(Debug, thiserror::Error)]
#[error("the store could not be opened: {0}")]
pub struct OpenError(#[from] io::Error);

struct Shared {
    desk: Mutex<Desk>,
    /// Rung when the writer has something to look at.
    bell: Condvar,
    pace: Pace,
    unsaved: watch::Sender<Unsaved>,
}

struct Desk {
    settings: Tray<Settings>,
    state: Tray<State>,
    /// Who waits until all is written.
    waiting: Vec<oneshot::Sender<Result<(), Unsaved>>>,
    /// When a file that is not to be written now is looked at again.
    look_again: Option<Instant>,
    is_ending: bool,
    /// The writer is gone, so nobody may wait for it.
    is_over: bool,
}

/// The files, which only the writer touches after the start.
struct Files {
    settings: PaperFile,
    state: PaperFile,
}

/// What the writer took from the desk.
struct Work {
    settings: Option<Arc<Settings>>,
    state: Option<Arc<State>>,
    waiting: Vec<oneshot::Sender<Result<(), Unsaved>>>,
    is_looking_again: bool,
    is_last: bool,
}

impl Store {
    /// Reads `settings.json` in `config` and `state.json` in `state`; the folders are made if they are not there. **This waits for the disk.**
    ///
    /// Files that are gone, damaged or can't be read are no error: there is always something to work with, and the notices say what happened.
    ///
    /// # Errors
    ///
    /// Only if the system gives no thread for writing.
    pub fn open(config: &Path, state: &Path) -> Result<Opened, OpenError> {
        Self::open_on(Arc::new(RealDisk), config, state, Pace::default())
    }

    pub(crate) fn open_on(disk: Arc<dyn Disk>, config: &Path, state: &Path, pace: Pace) -> Result<Opened, OpenError> {
        let Found { file: settings_file, paper: settings, mut notices } = PaperFile::open::<Settings>(Arc::clone(&disk), config);
        let Found { file: state_file, paper: state, notices: more } = PaperFile::open::<State>(disk, state);
        notices.extend(more);
        let now = Instant::now();
        let mut settings = Tray::new(settings, settings_file.is_due(), now);
        let mut state = Tray::new(state, state_file.is_due(), now);
        if settings_file.is_held() {
            settings.close();
        }
        if state_file.is_held() {
            state.close();
        }
        let shared = Arc::new(Shared {
            desk: Mutex::new(Desk {
                settings,
                state,
                waiting: Vec::new(),
                look_again: (settings_file.may_come_free() || state_file.may_come_free()).then(|| now + pace.held),
                is_ending: false,
                is_over: false,
            }),
            bell: Condvar::new(),
            pace,
            unsaved: watch::Sender::new(Unsaved::default()),
        });
        let files = Files { settings: settings_file, state: state_file };
        let writer = std::thread::Builder::new().name("store".to_owned()).spawn({
            let shared = Arc::clone(&shared);
            move || shared.write_until_the_end(files)
        })?;
        Ok(Opened { store: Self { shared, writer: Some(writer) }, notices })
    }

    /// The settings as they are now.
    #[must_use]
    pub fn settings(&self) -> Arc<Settings> {
        self.shared.desk().settings.paper()
    }

    /// Changes the settings. They count at once and are written a moment later. `change` must not use this store.
    pub fn change_settings<R>(&self, change: impl FnOnce(&mut Settings) -> R) -> R {
        let result = self.shared.desk().settings.change(Instant::now(), change);
        self.shared.bell.notify_one();
        result
    }

    /// The state as it is now.
    #[must_use]
    pub fn state(&self) -> Arc<State> {
        self.shared.desk().state.paper()
    }

    /// Changes the state. It counts at once and is written a moment later. `change` must not use this store.
    pub fn change_state<R>(&self, change: impl FnOnce(&mut State) -> R) -> R {
        let result = self.shared.desk().state.change(Instant::now(), change);
        self.shared.bell.notify_one();
        result
    }

    /// Changes something of the state that the user knows nothing of, as where the window stands. It is written as every change, but as long as the
    /// file is held it makes nothing unsaved, and what comes to stand in the file takes its place. `change` must not use this store.
    pub fn note_state<R>(&self, change: impl FnOnce(&mut State) -> R) -> R {
        let result = self.shared.desk().state.note(Instant::now(), change);
        self.shared.bell.notify_one();
        result
    }

    /// Whether a file is held that may come free while the app runs. When this turns false, the settings and the state may be others than before.
    #[must_use]
    pub fn is_held(&self) -> bool {
        self.shared.desk().look_again.is_some()
    }

    /// What can't be written at the moment, for the interface to tell and to take back when it worked after all.
    #[must_use]
    pub fn unsaved(&self) -> watch::Receiver<Unsaved> {
        self.shared.unsaved.subscribe()
    }

    /// Writes all that is changed now and waits for it: for the end of the app, and before something that must not be forgotten goes on.
    ///
    /// # Errors
    ///
    /// What is only in memory, and why. It is tried again later as long as the store is there.
    pub async fn settle(&self) -> Result<(), Unsaved> {
        let (answer, answered) = oneshot::channel();
        {
            let mut desk = self.shared.desk();
            if desk.is_over {
                return Err(nobody_writes());
            }
            desk.waiting.push(answer);
        }
        self.shared.bell.notify_one();
        // The writer answers everybody before it ends. If it panics the answers are dropped.
        answered.await.unwrap_or_else(|_| Err(nobody_writes()))
    }
}

fn nobody_writes() -> Unsaved {
    let gone = || Some(Trouble::Other("the app can't write its files any more".to_owned()));
    Unsaved { settings: gone(), state: gone() }
}

/// Sees to it that nobody waits for a writer that is gone, whatever ended it.
struct LastWord<'a>(&'a Shared);

impl Drop for LastWord<'_> {
    fn drop(&mut self) {
        // Told first, so that whoever gets no answer finds it here.
        if std::thread::panicking() {
            self.0.unsaved.send_replace(nobody_writes());
        }
        let mut desk = self.0.desk();
        desk.is_over = true;
        desk.waiting.clear();
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        self.shared.desk().is_ending = true;
        self.shared.bell.notify_one();
        if self.writer.take().is_some_and(|writer| writer.join().is_err()) {
            tracing::error!("the writer of the store ended early");
        }
    }
}

impl Shared {
    /// A panic of somebody's change leaves the desk as it was before, so it can be used on.
    fn desk(&self) -> MutexGuard<'_, Desk> {
        self.desk.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn write_until_the_end(&self, mut files: Files) {
        let _last_word = LastWord(self);
        loop {
            let work = self.next_work();
            if work.is_looking_again {
                self.look_again(&mut files);
            }
            let settings = work.settings.map(|paper| files.settings.write(&*paper));
            let state = work.state.map(|paper| files.state.write(&*paper));
            let unsaved = self.note(settings.as_ref(), state.as_ref());
            for waiting in work.waiting {
                // Whoever asked may have gone.
                let _ = waiting.send(if unsaved.is_nothing() { Ok(()) } else { Err(unsaved.clone()) });
            }
            if work.is_last {
                return;
            }
        }
    }

    /// The other running app may be gone, or a drive be there again.
    fn look_again(&self, files: &mut Files) {
        let (settings, state) = (files.settings.may_come_free(), files.state.may_come_free());
        files.settings.try_again(|paper| self.desk().settings.replace(paper));
        files.state.try_again(|paper| self.desk().state.replace(paper));
        let mut desk = self.desk();
        if settings && !files.settings.may_come_free() {
            desk.settings.free();
        }
        if state && !files.state.may_come_free() {
            desk.state.free();
        }
        let is_left = files.settings.may_come_free() || files.state.may_come_free();
        desk.look_again = is_left.then(|| Instant::now() + self.pace.held);
    }

    /// Sleeps until something is to be done.
    fn next_work(&self) -> Work {
        let mut desk = self.desk();
        loop {
            let now = Instant::now();
            let in_a_hurry = desk.is_ending || !desk.waiting.is_empty();
            let (settings, state) = (desk.settings.due(&self.pace), desk.state.due(&self.pace));
            let is_due = |due: Option<Instant>| in_a_hurry || due.is_some_and(|due| due <= now);
            // Whoever is in a hurry wants it written now, if there is a way.
            let is_looking_again = desk.look_again.is_some_and(|time| in_a_hurry || time <= now);
            if in_a_hurry || is_looking_again || is_due(settings) || is_due(state) {
                return Work {
                    settings: if is_due(settings) { desk.settings.take() } else { None },
                    state: if is_due(state) { desk.state.take() } else { None },
                    waiting: std::mem::take(&mut desk.waiting),
                    is_looking_again,
                    is_last: desk.is_ending,
                };
            }
            desk = match settings.into_iter().chain(state).chain(desk.look_again).min() {
                Some(due) => self.bell.wait_timeout(desk, due - now).unwrap_or_else(PoisonError::into_inner).0,
                None => self.bell.wait(desk).unwrap_or_else(PoisonError::into_inner),
            };
        }
    }

    /// Notes what became of the writes and gives all that is unsaved now.
    fn note(&self, settings: Option<&Result<(), Trouble>>, state: Option<&Result<(), Trouble>>) -> Unsaved {
        let now = Instant::now();
        let mut desk = self.desk();
        if let Some(result) = settings {
            desk.settings.done(result, now, &self.pace);
        }
        if let Some(result) = state {
            desk.state.done(result, now, &self.pace);
        }
        drop(desk);
        let mut unsaved = self.unsaved.borrow().clone();
        for (place, result) in [(&mut unsaved.settings, settings), (&mut unsaved.state, state)] {
            if let Some(result) = result {
                if let Err(trouble) = result {
                    // The words of the system can have a path in them.
                    tracing::warn!("a file of the store could not be written");
                    tracing::debug!(%trouble, "the reason");
                }
                *place = result.as_ref().err().cloned();
            }
        }
        self.unsaved.send_if_modified(|told| {
            let is_new = *told != unsaved;
            told.clone_from(&unsaved);
            is_new
        });
        unsaved
    }
}
