//! The core, and the one repository that is open. Every screen takes both from here; nobody else makes a [`Core`] or opens a [`Repo`].
//!
//! For the writer of a screen:
//!
//! - [`core()`] is the app, [`repo()`] the open repository. Both are cheap copies; take them anew for each question.
//! - Hear [`desk::News::Repository`] through `desk::news()`: another repository is open, or none. Forget what was shown and ask `repo()` again.
//! - Hear the core's events through [`events()`], in `initialize`: `open::events().listen(self.qt_thread(), |object, event| …)`. An
//!   `Event::Changed(id, part)` counts only if [`is_open`] says so of its id.
//! - To go somewhere else: [`open()`], [`open_worktree`]. What goes wrong there is told from here, and so is the question of trust.
//! - A dialog that Rust wants open: [`want`]. `Repository.wanted(dialog, text)` tells QML, and `WindowBody` opens what stands in `dialogs` under that
//!   name, with `text` in the dialog's property `start`.
//! - What is shown is acted on in the repository it was read from: keep that [`Repo`] with the rows and ask [`is_here`] before a click counts. A dialog
//!   about the open repository has `ofRepository: true`, and a question `.of(Spot::of(&repo))`: both go when another one or another worktree opens.
//! - QML sees the open repository as the singleton `Repository` (`bridge/repository.rs`): `shown`, `key`, `name`, `folder`, `coming`.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

use asya_for_git_core::{Arrival, Core, Event, Install, Opening, Parts, Repo, TrustQuestion};
use asya_for_git_model::{Failure, FailureKind, RepositoryId, WayOut};
use asya_for_git_store::State as SavedState;
use asya_for_git_system::single::Request;

use crate::{
    arrivals, asked,
    commands::{CommandId, State},
    desk::{self, News},
    ending, environment,
    hub::Hub,
    notices::{self, Act, Banner, Kind},
    signing,
};

static CORE: OnceLock<Core> = OnceLock::new();
static EVENTS: Hub<Event> = Hub::new();
static PLACE: Mutex<Place<Repo>> = Mutex::new(Place::new());
/// Openings come one after the other: each leaves what the one before opened.
static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// A folder of files: a repository, and which of its worktrees. All worktrees share the id, so the id alone never says what is shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spot {
    pub(crate) id: RepositoryId,
    pub(crate) folder: PathBuf,
}

impl Spot {
    pub(crate) fn of(repo: &Repo) -> Self {
        Self { id: repo.id(), folder: repo.folder() }
    }
}

/// A dialog that the window is to open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Want {
    /// Its name among the `dialogs` of the window.
    pub(crate) dialog: &'static str,
    /// What it starts with.
    pub(crate) text: String,
}

/// What the user has to agree to before something can go on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Question {
    /// The repository would start these programs. With the worktree that was asked for, if one was.
    Programs(TrustQuestion, Option<PathBuf>),
    /// This folder belongs to somebody else. Then this is done again.
    Owner(PathBuf, Again),
}

/// What is done again when the user agreed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Again {
    Open(RepositoryId, Option<PathBuf>),
    Add(PathBuf),
    /// The repository of the list is in this folder now.
    Locate(RepositoryId, PathBuf),
}

/// What is open and what is on its way.
struct Place<R> {
    /// The number of the last opening. An older one has nothing to say any more.
    turn: u64,
    repo: Option<R>,
    coming: Option<RepositoryId>,
    /// With its number. An answer names it, so that a yes never counts for another question than the one that was read.
    question: Option<(i32, Question)>,
    /// The number of the last question.
    asked: i32,
    wanted: Vec<Want>,
    is_seen: bool,
}

impl<R> Place<R> {
    const fn new() -> Self {
        Self { turn: 0, repo: None, coming: None, question: None, asked: 0, wanted: Vec::new(), is_seen: true }
    }

    /// Another one is asked for. What was open stays until that is there.
    fn begin(&mut self, id: RepositoryId) -> u64 {
        self.turn += 1;
        self.coming = Some(id);
        self.question = None;
        self.turn
    }

    /// It is open. Gives the one to leave: that before, or this one if it came too late.
    fn arrive(&mut self, turn: u64, repo: R) -> Option<R> {
        if turn != self.turn {
            return Some(repo);
        }
        self.coming = None;
        self.repo.replace(repo)
    }

    /// It did not open. False if nobody waits for it any more.
    fn stop(&mut self, turn: u64) -> bool {
        let is_current = turn == self.turn;
        if is_current {
            self.coming = None;
        }
        is_current
    }

    /// Asks this instead of what was asked before. Gives its number.
    fn put(&mut self, question: Question) -> i32 {
        self.asked = self.asked.checked_add(1).unwrap_or(1);
        self.question = Some((self.asked, question));
        self.asked
    }

    /// The question with this number, if it is still the one that is asked.
    fn take(&mut self, number: i32) -> Option<Question> {
        self.question.take_if(|(asked, _)| *asked == number).map(|(_, question)| question)
    }

    /// Nothing is open any more, and nothing is on its way.
    fn close(&mut self) -> Option<R> {
        self.turn += 1;
        self.coming = None;
        self.repo.take()
    }
}

fn place() -> MutexGuard<'static, Place<Repo>> {
    PLACE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Makes the core, for the start of the app: once, after the desk was opened and before the window.
///
/// # Errors
/// If the system lets no secure connection be made.
pub(crate) fn begin() -> Result<(), Failure> {
    let Some(store) = desk::store() else { return Err(Failure::new(FailureKind::Unknown)) };
    let program = std::env::current_exe().ok();
    let bundled = program.as_deref().and_then(Path::parent).and_then(bundled_git);
    let tell = Arc::new(|event: Event| EVENTS.tell(&event));
    let core = Core::new(Parts::of_this_computer(store, bundled, environment::of_the_user(), tell)?);
    let last = core.last_opened();
    let settling = core.clone();
    if CORE.set(core).is_err() {
        tracing::error!("the core was made twice");
        return Ok(());
    }
    ending::before_end("core", move || async move { settling.settle().await });
    EVENTS.hear(|event| {
        heard(event);
        true
    });
    // An address or folder that comes with the start goes before the last one: its turn is later.
    if let Some(id) = last {
        self::open(id);
    }
    arrivals::open_with(arrived);
    look_at_all();
    Ok(())
}

/// The `git` that the packages for Windows and macOS put beside the program (`packaging/README.md`, "The Git we ship").
fn bundled_git(beside: &Path) -> Option<Install> {
    let install = if cfg!(target_os = "windows") {
        Install { program: Some(beside.join(r"git\cmd\git.exe")), ..Install::default() }
    } else if cfg!(target_os = "macos") {
        let git = beside.parent()?.join("Resources/git");
        Install {
            program: Some(git.join("bin/git")),
            parts: Some(git.join("libexec/git-core")),
            templates: Some(git.join("share/git-core/templates")),
            system_config: Some(git.join("etc/gitconfig")),
            ..Install::default()
        }
    } else {
        return None;
    };
    // Run from where it was built, there is none: that of the computer then.
    install.program.as_ref().is_some_and(|program| program.is_file()).then_some(install)
}

/// The core. None while the app can't start, and in tests of QML.
#[must_use]
pub fn core() -> Option<&'static Core> {
    CORE.get()
}

/// What the core tells. Whoever hears it must not call the core from there, unless it is an object of Qt, which hears it on its own thread.
#[must_use]
pub fn events() -> &'static Hub<Event> {
    &EVENTS
}

/// The repository that is open.
#[must_use]
pub fn repo() -> Option<Repo> {
    place().repo.clone()
}

/// What is open: the repository and the worktree.
pub(crate) fn here() -> Option<Spot> {
    repo().map(|repo| Spot::of(&repo))
}

/// Whether this is what is open, the worktree too. What was shown of another one is not acted on any more.
pub(crate) fn is_here(repo: &Repo) -> bool {
    here().is_some_and(|here| here == Spot::of(repo))
}

/// Whether this one is open, in any of its worktrees.
#[must_use]
pub fn is_open(id: RepositoryId) -> bool {
    place().repo.as_ref().is_some_and(|repo| repo.id() == id)
}

/// The one that is being opened.
pub(crate) fn coming() -> Option<RepositoryId> {
    place().coming
}

/// What waits for the user's word, with its number.
pub(crate) fn question() -> Option<(i32, Question)> {
    place().question.clone()
}

/// What fills the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Page {
    /// The very first start.
    Welcome,
    /// No repository yet: "Let's get started".
    Begin,
    /// There are some, and none is open.
    Choose,
    /// The open repository.
    Repository,
}

/// The user went through the welcome, or passed it over.
const WELCOMED: &str = "welcome";

/// What fills the window now.
pub(crate) fn page() -> Page {
    page_of(&desk::state(), place().repo.is_some())
}

fn page_of(state: &SavedState, is_open: bool) -> Page {
    // An account alone ends it not: after the sign-in come name and email.
    let is_new = || state.clone().tell_once(WELCOMED);
    match (is_open, state.repositories().is_empty()) {
        (true, _) => Page::Repository,
        (false, false) => Page::Choose,
        (false, true) if is_new() => Page::Welcome,
        (false, true) => Page::Begin,
    }
}

/// The welcome is over, for good.
pub(crate) fn end_welcome() {
    desk::change_state(|state| {
        state.tell_once(WELCOMED);
    });
    desk::news().tell(&News::Repository);
}

/// The dialogs that were asked for since the last time.
pub(crate) fn take_wanted() -> Vec<Want> {
    std::mem::take(&mut place().wanted)
}

/// Has the window open one of its dialogs, with `text` in it.
pub fn want(dialog: &'static str, text: impl Into<String>) {
    place().wanted.push(Want { dialog, text: text.into() });
    desk::news().tell(&News::Wanted);
}

/// Opens a repository of the list. What is open stays until then, and also if this does not work.
pub fn open(id: RepositoryId) {
    go(id, None);
}

/// Goes to another worktree of a repository.
pub fn open_worktree(id: RepositoryId, folder: PathBuf) {
    go(id, Some(folder));
}

fn go(id: RepositoryId, worktree: Option<PathBuf>) {
    let Some(core) = core() else { return };
    notices::action_begins();
    let turn = place().begin(id);
    desk::news().tell(&News::Repository);
    desk::spawn(async move {
        let _one = ONE.lock().await;
        if place().turn != turn {
            return;
        }
        let answer = match &worktree {
            Some(folder) => core.open_worktree(id, folder).await,
            None => core.open(id).await,
        };
        match answer {
            Ok(Opening::Ready(repo)) => is_there(turn, &repo),
            Ok(Opening::Trust(question)) => ask(turn, Question::Programs(question, worktree)),
            Err(failure) => did_not_open(turn, id, worktree, &failure),
        }
    });
}

fn is_there(turn: u64, repo: &Repo) {
    let (before, is_seen) = {
        let mut place = place();
        (place.arrive(turn, repo.clone()), place.is_seen)
    };
    repo.set_seen(is_seen);
    if let Some(before) = before {
        before.leave();
    }
    tell_which();
}

fn ask(turn: u64, question: Question) {
    let number = {
        let mut place = place();
        if !place.stop(turn) {
            return;
        }
        place.put(question)
    };
    show_question(number);
}

fn show_question(number: i32) {
    desk::news().tell(&News::Repository);
    want("trust-repository", number.to_string());
}

/// Asks whether a folder of somebody else is trusted, and then does this again.
pub(crate) fn ask_owner(folder: PathBuf, again: Again) {
    let number = place().put(Question::Owner(folder, again));
    show_question(number);
}

fn did_not_open(turn: u64, id: RepositoryId, worktree: Option<PathBuf>, failure: &Failure) {
    if let FailureKind::OwnedByOther(folder) = &failure.kind {
        ask(turn, Question::Owner(folder.clone(), Again::Open(id, worktree)));
        return;
    }
    if !place().stop(turn) {
        return;
    }
    desk::news().tell(&News::Repository);
    let again: Act = Arc::new(move || go(id, worktree.clone()));
    let locate: Act = Arc::new(move || want("locate-repository", id.0.to_string()));
    notices::failed("The repository could not be opened.", failure, &[(WayOut::Retry, again), (WayOut::Locate, locate)]);
}

/// The commands that need nothing but an open repository. What else there is to be asked is decided in `possible.rs`, and for "Find" in `diff`.
pub(crate) const WITH_ONE: [CommandId; 12] = [
    CommandId::UpdateSubmodules,
    CommandId::GetLargeFiles,
    CommandId::BringBack,
    CommandId::RepositorySettings,
    CommandId::Worktrees,
    CommandId::Branches,
    CommandId::RemoveRepository,
    CommandId::OpenTerminal,
    CommandId::ShowInFolder,
    CommandId::OpenEditor,
    CommandId::OpenOtherEditor,
    CommandId::History,
];

/// Another one is open, or none. Commands for an open repository that are done here go with it.
fn tell_which() {
    let state = || if place().repo.is_some() { State::on() } else { State::off("Open a repository first") };
    desk::set_commands(WITH_ONE.map(|id| (id, state())).into_iter().chain([(CommandId::Find, crate::diff::find())]));
    desk::news().tell(&News::Repository);
}

/// The user agrees to the question with this number, or not. Without it nothing of the repository is started, and what was open stays.
pub(crate) fn answer(number: i32, agrees: bool) {
    let question = place().take(number);
    desk::news().tell(&News::Repository);
    let (Some(question), Some(core), true) = (question, core(), agrees) else { return };
    match question {
        Question::Programs(question, worktree) => {
            core.trust(&question);
            go(question.repository, worktree);
        }
        Question::Owner(folder, again) => {
            desk::spawn(async move {
                match core.trust_owner(&folder).await {
                    Ok(()) => match again {
                        Again::Open(id, worktree) => go(id, worktree),
                        Again::Add(folder) => add(folder),
                        Again::Locate(id, folder) => locate(id, folder),
                    },
                    Err(failure) => notices::failed("The folder could not be trusted.", &failure, &[]),
                }
            });
        }
    }
}

/// Puts the repository of a folder into the list and opens it. Where there is none, creating one is offered.
pub fn add(folder: PathBuf) {
    let Some(core) = core() else { return };
    desk::spawn(async move {
        match core.add(&folder).await {
            Ok(id) => self::open(id),
            Err(failure) => was_not_added(folder, &failure),
        }
    });
}

/// A repository of the list is in another folder now. Opens it there.
fn locate(id: RepositoryId, folder: PathBuf) {
    let Some(core) = core() else { return };
    desk::spawn(async move {
        match core.locate(id, &folder).await {
            Ok(()) => self::open(id),
            Err(failure) => {
                let again: Act = Arc::new(move || locate(id, folder.clone()));
                notices::failed("The repository could not be found there.", &failure, &[(WayOut::Retry, again)]);
            }
        }
    });
}

/// Why a folder did not come into the list: what the user can do instead.
pub(crate) fn was_not_added(folder: PathBuf, failure: &Failure) {
    match &failure.kind {
        FailureKind::RepositoryGone(_) => want("add-repository", folder.to_string_lossy()),
        FailureKind::OwnedByOther(owned) => ask_owner(owned.clone(), Again::Add(folder)),
        _ => {
            let again: Act = Arc::new(move || add(folder.clone()));
            notices::failed("The repository could not be added.", failure, &[(WayOut::Retry, again)]);
        }
    }
}

/// Takes a repository from the list; its folder stays. If it was open, none is then.
pub(crate) fn remove(id: RepositoryId) {
    let Some(core) = core() else { return };
    close_if(id);
    core.remove(id);
}

/// It is not open any more, if it was or was about to be.
pub(crate) fn close_if(id: RepositoryId) {
    let closed = {
        let mut place = place();
        let is_it = place.repo.as_ref().is_some_and(|repo| repo.id() == id) || place.coming == Some(id);
        is_it.then(|| place.close())
    };
    if let Some(before) = closed {
        if let Some(repo) = before {
            repo.leave();
        }
        tell_which();
    }
}

/// Whether the user sees the window. While not, nothing is looked at now and then.
pub(crate) fn set_seen(is_seen: bool) {
    let repo = {
        let mut place = place();
        place.is_seen = is_seen;
        place.repo.clone()
    };
    if let Some(repo) = repo {
        repo.set_seen(is_seen);
    }
}

/// Whether the user works in the window. One that lies under others is not looked at, though no system says so.
static IS_ACTIVE: AtomicBool = AtomicBool::new(false);

pub(crate) fn set_active(is_active: bool) {
    let was_active = IS_ACTIVE.swap(is_active, Ordering::AcqRel);
    // Perhaps from the page where they opened a pull request.
    if is_active
        && !was_active
        && let Some(repo) = repo()
    {
        repo.ask_service_soon();
    }
}

pub(crate) fn is_active() -> bool {
    IS_ACTIVE.load(Ordering::Acquire)
}

/// Looks at all of the list in the background, for its marks and for where each comes from.
pub(crate) fn look_at_all() {
    static LOOKING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    if let Some(core) = core() {
        desk::spawn(async move {
            // One that is under way does for this one too.
            if let Ok(_one) = LOOKING.try_lock() {
                core.look_at_all().await;
            }
        });
    }
}

/// The app was started for something, or a later start handed it over. It came from outside, so it opens what is in the list or asks.
fn arrived(request: Request) {
    let Some(core) = core() else { return };
    let folder = if let Request::OpenFolder(folder) = &request { Some(folder.clone()) } else { None };
    desk::spawn(async move {
        match (core.arrived(request).await, folder) {
            (Ok(Arrival::Show), _) => {}
            (Ok(Arrival::Open(id)), _) => self::open(id),
            (Ok(Arrival::NoRepository(folder)), _) => want("add-repository", folder.to_string_lossy()),
            (Ok(Arrival::Clone(address)), _) => want("clone-repository", address.to_string()),
            (Err(failure), Some(folder)) => was_not_added(folder, &failure),
            (Err(failure), None) => notices::failed("The address could not be opened.", &failure, &[]),
        }
    });
}

/// What the core tells that belongs to no screen. It is said on the core's own threads, which wait, so the rest happens on another.
///
/// Every event is named, without a wildcard: a new one has to be given to somebody before this compiles. Nobody would miss one that is heard nowhere,
/// and the core can be waiting for its answer.
fn heard(event: &Event) {
    match event {
        Event::TrustNeeded(id) => {
            let id = *id;
            desk::spawn(async move {
                if is_open(id) {
                    self::open(id);
                }
            });
        }
        Event::Gone(id) => {
            let id = *id;
            desk::spawn(async move {
                if is_open(id) {
                    is_gone(id);
                }
            });
        }
        Event::SignInAgain(account) => {
            let (key, server) = (signing::account_key(account), account.host.as_str().to_owned());
            let act: Act = Arc::new(move || want("sign-in-again", key.clone()));
            let words = format!("Your sign-in at {server} does not count any more. Nothing here was lost.");
            notices::show(Banner::new(Kind::Warning, words).with_action("Sign in again…", act).about("sign-in"));
        }
        Event::Background(id, failure) => {
            let (id, failure) = (*id, failure.clone());
            desk::spawn(async move {
                if id.is_none_or(is_open) {
                    if matches!(failure.kind, FailureKind::HostChanged(_)) {
                        asked::changed_in_background(&failure);
                    } else {
                        notices::failed_in_background("Something in the background did not work.", &failure, &[]);
                    }
                }
            });
        }
        // In the order in which they are told: the end of a question never overtakes it.
        Event::Asked { number, repository, about } => asked::ask(*number, *repository, about),
        Event::AskedNoMore(number) => asked::no_more(*number),
        // Heard by the objects of the screens, in `initialize` of each in `bridge/`:
        // - `List`: the list of repositories, the open repository for its name, the remote button;
        // - `Accounts`: the accounts, and every screen that shows something of a service;
        // - `Changed`: every screen of a repository, each for its part;
        // - `Running`: the remote button and the commit box;
        // - `Cloning`: the cloner, which has the number.
        // And `News` by `telling.rs`, which has the notifications. It also hears the two about questions.
        Event::List | Event::Accounts | Event::Changed(..) | Event::Running(_) | Event::Cloning(..) | Event::News(_) => {}
    }
}

fn is_gone(id: RepositoryId) {
    let Some(folder) = repo().map(|repo| repo.folder()) else { return };
    close_if(id);
    // The repository itself can be there while the worktree that was open is not.
    let locate: Act = Arc::new(move || {
        if desk::state().repository(id).is_some_and(|saved| saved.missing) {
            want("locate-repository", id.0.to_string());
        } else {
            self::open(id);
        }
    });
    let is_missing = desk::state().repository(id).is_some_and(|saved| saved.missing);
    let words = if is_missing { "Find the folder…" } else { "Open the repository" };
    notices::show(Banner::new(Kind::Warning, format!("{} is not there any more.", folder.display())).with_action(words, locate));
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAMP: RepositoryId = RepositoryId(1);
    const BOW: RepositoryId = RepositoryId(2);

    #[test]
    fn what_is_open_stays_until_the_next_is_there() {
        let mut place = Place::new();
        let first = place.begin(LAMP);
        assert_eq!((place.arrive(first, "lamp"), place.repo, place.coming), (None, Some("lamp"), None));
        let second = place.begin(BOW);
        assert_eq!((place.repo, place.coming), (Some("lamp"), Some(BOW)));
        assert!(place.stop(second));
        assert_eq!((place.repo, place.coming), (Some("lamp"), None), "it did not open");
        let third = place.begin(BOW);
        assert_eq!((place.arrive(third, "bow"), place.repo), (Some("lamp"), Some("bow")), "the one before is left");
    }

    #[test]
    fn only_the_last_that_was_asked_for_opens() {
        let mut place = Place::new();
        let first = place.begin(LAMP);
        let second = place.begin(BOW);
        assert_eq!(place.arrive(first, "lamp"), Some("lamp"), "it came too late and is left");
        assert!(!place.stop(first) && place.coming == Some(BOW));
        assert_eq!((place.arrive(second, "bow"), place.repo), (None, Some("bow")));
    }

    #[test]
    fn what_was_closed_does_not_come_back() {
        let mut place = Place::new();
        let turn = place.begin(LAMP);
        assert_eq!(place.close(), None);
        assert_eq!((place.arrive(turn, "lamp"), place.repo), (Some("lamp"), None));
    }

    #[test]
    fn a_new_opening_forgets_the_old_question() {
        let mut place: Place<()> = Place::new();
        let number = place.put(Question::Owner("/boats".into(), Again::Add("/boats".into())));
        place.begin(LAMP);
        assert_eq!((place.question.is_none(), place.take(number)), (true, None));
    }

    #[test]
    fn a_yes_for_one_question_trusts_no_other() {
        let mut place: Place<()> = Place::new();
        let owner = |folder: &str| Question::Owner(folder.into(), Again::Add(folder.into()));
        let first = place.put(owner("/boats/lamp"));
        let second = place.put(owner("/boats/bow"));
        assert_eq!(place.take(first), None, "another one is asked by now");
        assert_eq!(place.take(second), Some(owner("/boats/bow")));
        assert_eq!(place.take(second), None, "pressed twice, it counts once");
    }

    #[test]
    fn the_welcome_comes_once_and_only_to_somebody_new() {
        let mut state = SavedState::default();
        assert_eq!((page_of(&state, false), page_of(&state, true)), (Page::Welcome, Page::Repository));
        state.tell_once(WELCOMED);
        assert_eq!(page_of(&state, false), Page::Begin);
        let mut state = SavedState::default();
        state.add_repository(Path::new("/boats/lamp"));
        assert_eq!(page_of(&state, false), Page::Choose);
    }

    #[test]
    fn no_git_is_made_up_where_none_was_shipped() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(bundled_git(folder.path()), None);
    }
}
