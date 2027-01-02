//! What the whole app has once: the store, the desktop's looks, the commands, and the threads that everything but drawing runs on. The objects of
//! the bridge are views of it.
//!
//! Before [`open`] there is nothing on it, and everything here answers as at the very first start: the window that says why the app can't start
//! is drawn like that.

use std::{
    future::Future,
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

use asya_for_git_store::{Settings, State, Store};
use asya_for_git_system::appearance::Appearance;
use tokio::{runtime::Handle, task::AbortHandle};

use crate::{
    commands::{self, CommandId, Handler, Table},
    hub::Hub,
    log, look,
};

/// What the objects of the frame hear of. What each of them shows, they ask for again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum News {
    /// The settings changed, or what the desktop is set to.
    Look,
    /// A command can be used or not any more, or has another name.
    Commands,
    /// A command is done by the window itself.
    Asked(CommandId),
    /// The banner or the dialog for something that went wrong.
    Notices,
    /// The question that is asked: [`crate::questions`].
    Questions,
    /// What `ssh` or `git` asks: [`crate::asked`].
    Ssh,
    /// The window's own buttons, or the room for those of the system.
    Frame,
    /// A screen reader should say this; true if it can't wait.
    Say(String, bool),
    /// Come to the front, with the token of the desktop.
    Front(Option<String>),
    /// Something that writes began or ended.
    Running,
    /// Another repository is open or on its way, or none, or something has to be agreed to first: [`crate::open`].
    Repository,
    /// A dialog was asked for: [`crate::open::want`].
    Wanted,
    /// Tags wait to be sent, or wait no more: `tags.rs`.
    Tags,
    /// Close the window and end.
    Quit,
}

struct Desk {
    store: Store,
    runtime: Handle,
}

static DESK: OnceLock<Desk> = OnceLock::new();
static SYSTEM: Mutex<Option<Appearance>> = Mutex::new(None);
static TABLE: Mutex<Option<Table>> = Mutex::new(None);
static NEWS: Hub<News> = Hub::new();
static HAS_TO_QUIT: AtomicBool = AtomicBool::new(false);

/// Puts everything on the desk. Once, before the window.
pub(crate) fn open(store: Store, runtime: Handle, system: Appearance) {
    if DESK.set(Desk { store, runtime }).is_err() {
        tracing::error!("the app was started twice in one program");
    }
    *SYSTEM.lock().unwrap_or_else(PoisonError::into_inner) = Some(system);
    settings_changed();
}

/// The store. None while the app can't start.
#[must_use]
pub fn store() -> Option<&'static Store> {
    DESK.get().map(|desk| &desk.store)
}

/// The settings as they are now.
#[must_use]
pub fn settings() -> Arc<Settings> {
    store().map(Store::settings).unwrap_or_default()
}

/// Changes the settings; all that show them hear of it.
pub fn change_settings(change: impl FnOnce(&mut Settings)) {
    if let Some(store) = store() {
        store.change_settings(change);
        settings_changed();
    }
}

/// The store read a file that was held until now: everything may be another than before.
pub(crate) fn read_again() {
    settings_changed();
    NEWS.tell(&News::Frame);
}

fn settings_changed() {
    let settings = settings();
    log::set_detailed(settings.advanced.detailed_log);
    set_commands(look::text_commands(settings.appearance.text_size));
    NEWS.tell(&News::Look);
}

/// What the app remembers from one start to the next.
#[must_use]
pub fn state() -> Arc<State> {
    store().map(Store::state).unwrap_or_default()
}

/// Changes what it remembers.
pub fn change_state(change: impl FnOnce(&mut State)) {
    if let Some(store) = store() {
        store.change_state(change);
    }
}

/// Notes in the state what the user knows nothing of, as where the window stands: it keeps nothing away that comes to stand in the file.
pub(crate) fn note_state(change: impl FnOnce(&mut State)) {
    if let Some(store) = store() {
        store.note_state(change);
    }
}

/// What the desktop is set to.
pub(crate) fn system_look() -> Appearance {
    SYSTEM.lock().unwrap_or_else(PoisonError::into_inner).unwrap_or_default()
}

pub(crate) fn system_look_changed(appearance: Appearance) {
    *SYSTEM.lock().unwrap_or_else(PoisonError::into_inner) = Some(appearance);
    NEWS.tell(&News::Look);
}

/// Runs `work` beside Qt's thread. None if the app did not start or ends.
pub fn spawn(work: impl Future<Output = ()> + Send + 'static) -> Option<AbortHandle> {
    DESK.get().map(|desk| desk.runtime.spawn(work).abort_handle())
}

/// Waits for `work` on this thread, which is Qt's: only where the system waits for the answer. None if the app did not start.
pub(crate) fn wait_for<A>(work: impl Future<Output = A>) -> Option<A> {
    DESK.get().map(|desk| desk.runtime.block_on(work))
}

/// The window is to close and the app to end. It is remembered for a window that is not there yet.
pub(crate) fn quit() {
    HAS_TO_QUIT.store(true, Ordering::Release);
    NEWS.tell(&News::Quit);
}

/// Whether [`quit`] was said before anybody could hear it. Only the first who asks is told.
pub(crate) fn take_quit() -> bool {
    HAS_TO_QUIT.swap(false, Ordering::AcqRel)
}

/// The news of the frame. The core's events have a [`Hub`] of their own.
#[must_use]
pub fn news() -> &'static Hub<News> {
    &NEWS
}

fn table() -> MutexGuard<'static, Option<Table>> {
    TABLE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Reads the table of commands. `read` must not use the desk.
pub(crate) fn with_commands<R>(read: impl FnOnce(&Table) -> R) -> R {
    read(table().get_or_insert_with(commands::of_the_frame))
}

/// Says who does a command. From then on it can be used, if its state allows.
pub fn handle_command(id: CommandId, handler: Handler) {
    table().get_or_insert_with(commands::of_the_frame).handle(id, handler);
    NEWS.tell(&News::Commands);
}

/// Says which commands make sense now, and why not. They are told of together.
pub fn set_commands(states: impl IntoIterator<Item = (CommandId, commands::State)>) {
    let mut table = table();
    let known = table.get_or_insert_with(commands::of_the_frame);
    let mut is_other = false;
    for (id, state) in states {
        is_other |= known.set(id, state);
    }
    drop(table);
    if is_other {
        NEWS.tell(&News::Commands);
    }
}

/// Does what a command says, wherever it was chosen. One that makes no sense now does nothing.
pub fn run_command(id: CommandId) {
    // Outside the lock: what it does may set commands.
    match with_commands(|table| table.handler(id).cloned()) {
        Some(Handler::Does(what)) => what(),
        Some(Handler::Window) => NEWS.tell(&News::Asked(id)),
        None => tracing::debug!(command = id.command().name, "nothing to do for it now"),
    }
}

/// Has a screen reader say what changed without a key of the user: a push that ended, a check that failed.
pub fn say(text: impl Into<String>, is_urgent: bool) {
    NEWS.tell(&News::Say(text.into(), is_urgent));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_end_that_is_asked_for_early_is_remembered_once() {
        assert!(!take_quit());
        quit();
        assert!(take_quit() && !take_quit());
    }
}
