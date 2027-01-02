//! What the window has to tell: the line under the toolbar for what just ended, and the dialog for what went wrong (docs/DESIGN.md §8). Both
//! can be asked for from any thread.
//!
//! All texts are plain; a name from a repository can stand in them.

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, PoisonError},
};

use asya_for_git_model::{Failure, FailureKind, WayOut};

use crate::{
    asked,
    desk::{self, News},
};

/// What a button does. It is called on Qt's thread and must not take long.
pub type Act = Arc<dyn Fn() + Send + Sync>;

/// How many banners wait under the one that is shown.
const WAITING: usize = 8;

/// What kind of news a banner has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Something ended well.
    Done,
    /// Something to know.
    Info,
    /// Something to look after.
    Warning,
    /// Something went wrong.
    Problem,
}

/// The line under the toolbar. "Merged **longer-bow** into main. Undo"
#[derive(Clone)]
pub struct Banner {
    kind: Kind,
    text: String,
    action: Option<(String, Act)>,
    /// What it is about, for one that is taken back when it is over.
    about: Option<&'static str>,
}

impl Banner {
    /// With this text.
    pub fn new(kind: Kind, text: impl Into<String>) -> Self {
        Self { kind, text: text.into(), action: None, about: None }
    }

    /// With a way back or on: "Undo".
    #[must_use]
    pub fn with_action(self, words: impl Into<String>, act: Act) -> Self {
        Self { action: Some((words.into(), act)), ..self }
    }

    /// About something that lasts: a second one takes the place of the first, and [`take_back`] removes it.
    #[must_use]
    pub fn about(self, what: &'static str) -> Self {
        Self { about: Some(what), ..self }
    }
}

/// The dialog for something that went wrong.
#[derive(Clone)]
struct Trouble {
    title: String,
    text: String,
    details: String,
    ways: Vec<(&'static str, Act)>,
}

#[derive(Default)]
struct Notices {
    /// The last is shown.
    banners: Vec<Banner>,
    /// The first is shown.
    troubles: VecDeque<Trouble>,
}

/// What QML draws.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Shown {
    pub(crate) banner_kind: Kind,
    pub(crate) banner_text: String,
    pub(crate) banner_action: String,
    pub(crate) has_trouble: bool,
    pub(crate) title: String,
    pub(crate) text: String,
    pub(crate) details: String,
    pub(crate) ways: Vec<&'static str>,
}

static NOTICES: Mutex<Notices> = Mutex::new(Notices { banners: Vec::new(), troubles: VecDeque::new() });

fn change<R>(change: impl FnOnce(&mut Notices) -> R) -> R {
    let result = change(&mut NOTICES.lock().unwrap_or_else(PoisonError::into_inner));
    desk::news().tell(&News::Notices);
    result
}

/// Shows a banner.
pub fn show(banner: Banner) {
    change(|notices| notices.show(banner));
}

/// What a banner was about is over.
pub fn take_back(what: &'static str) {
    change(|notices| notices.banners.retain(|banner| banner.about != Some(what)));
}

/// The next action begins: what the last one did is no news any more, and its way back may be closed.
pub fn action_begins() {
    change(|notices| notices.banners.retain(|banner| banner.kind != Kind::Done));
}

/// Something the user asked for did not work, which no [`Failure`] describes. `title` is a sentence for what did not work.
pub fn trouble(title: &str, text: &str) {
    let trouble = Trouble { title: title.to_owned(), text: text.to_owned(), details: String::new(), ways: Vec::new() };
    change(|notices| notices.fail(trouble));
}

/// Something the user asked for did not work: a dialog. `title` says what, "The branch was not pushed"; `ways` are those ways out that whoever
/// calls can go. They are offered in the order of [`Failure::ways_out`]. What the user stopped themselves is not told.
pub fn failed(title: &str, failure: &Failure, ways: &[(WayOut, Act)]) {
    failed_with(title, failure, ways, None);
}

/// The same with a way out more that only whoever calls knows, whatever the failure: what its button says, and what it does.
pub(crate) fn failed_with(title: &str, failure: &Failure, ways: &[(WayOut, Act)], own: Option<(&'static str, Act)>) {
    if failure.kind != FailureKind::Cancelled {
        let trouble = trouble_of(title, failure, ways, own);
        change(|notices| notices.fail(trouble));
    }
}

fn trouble_of(title: &str, failure: &Failure, ways: &[(WayOut, Act)], own: Option<(&'static str, Act)>) -> Trouble {
    let mut ways = offered(failure, ways);
    ways.extend(own);
    Trouble { title: title.to_owned(), text: asked::of_failure(failure), details: failure.details.clone(), ways }
}

/// Something nobody asked for did not work: at most a banner. Being offline is said by the toolbar alone.
pub fn failed_in_background(title: &str, failure: &Failure, ways: &[(WayOut, Act)]) {
    if matches!(failure.kind, FailureKind::Cancelled | FailureKind::Offline) {
        return;
    }
    let mut banner = Banner::new(Kind::Warning, format!("{title} {}", asked::of_failure(failure))).about("background");
    if let Some((words, act)) = offered(failure, ways).into_iter().next() {
        banner = banner.with_action(words, act);
    }
    show(banner);
}

fn offered(failure: &Failure, ways: &[(WayOut, Act)]) -> Vec<(&'static str, Act)> {
    let can = |wanted: &WayOut| ways.iter().find(|(way, _)| way == wanted).map(|(_, act)| (words(*wanted), Arc::clone(act)));
    failure.ways_out().iter().filter_map(can).collect()
}

/// A way out on a button.
const fn words(way: WayOut) -> &'static str {
    match way {
        WayOut::Retry => "Try again",
        WayOut::SignIn => "Sign in…",
        WayOut::Pull => "Pull",
        WayOut::Fetch => "Fetch",
        WayOut::SolveConflicts => "Solve conflicts…",
        WayOut::Stash => "Stash changes",
        WayOut::WithoutHooks => "Go on without hooks",
        WayOut::SetIdentity => "Set name and email…",
        WayOut::GetGit => "Choose Git…",
        WayOut::Trust => "Trust this repository…",
        WayOut::Fork => "Fork this repository…",
        WayOut::Locate => "Find the folder…",
        WayOut::OpenWorktree => "Open the worktree",
        WayOut::RemoveLock => "Remove the lock…",
        WayOut::UseFolder => "Use this folder",
    }
}

pub(crate) fn shown() -> Shown {
    NOTICES.lock().unwrap_or_else(PoisonError::into_inner).shown()
}

/// The banner's button. The banner goes first: what the button does may show the next.
pub(crate) fn act_on_banner() {
    if let Some((_, act)) = change(|notices| notices.banners.pop()).and_then(|banner| banner.action) {
        act();
    }
}

/// The banner's ×.
pub(crate) fn close_banner() {
    change(|notices| notices.banners.pop());
}

/// The dialog is closed: with one of its ways out, or with none.
pub(crate) fn close_trouble(way: Option<usize>) {
    let trouble = change(|notices| notices.troubles.pop_front());
    if let Some((_, act)) = trouble.zip(way).and_then(|(trouble, way)| trouble.ways.into_iter().nth(way)) {
        act();
    }
}

impl Notices {
    fn show(&mut self, banner: Banner) {
        // What ended before is no news beside what ended now.
        self.banners.retain(|old| old.kind != Kind::Done && (old.about.is_none() || old.about != banner.about));
        if self.banners.len() == WAITING {
            self.banners.remove(0);
        }
        self.banners.push(banner);
    }

    fn fail(&mut self, trouble: Trouble) {
        // Pressed twice, it still went wrong in one way.
        let is_known = |known: &Trouble| (&known.title, &known.text, &known.details) == (&trouble.title, &trouble.text, &trouble.details);
        if !self.troubles.iter().any(is_known) {
            self.troubles.push_back(trouble);
        }
    }

    fn shown(&self) -> Shown {
        let banner = self.banners.last();
        let trouble = self.troubles.front();
        let words = |of: fn(&Trouble) -> &String| trouble.map(of).cloned().unwrap_or_default();
        Shown {
            banner_kind: banner.map_or(Kind::Done, |banner| banner.kind),
            banner_text: banner.map(|banner| banner.text.clone()).unwrap_or_default(),
            banner_action: banner.and_then(|banner| Some(banner.action.as_ref()?.0.clone())).unwrap_or_default(),
            has_trouble: trouble.is_some(),
            title: words(|trouble| &trouble.title),
            text: words(|trouble| &trouble.text),
            details: words(|trouble| &trouble.details),
            ways: trouble.map(|trouble| trouble.ways.iter().map(|(words, _)| *words).collect()).unwrap_or_default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nothing() -> Act {
        Arc::new(|| {})
    }

    fn trouble(text: &str) -> Trouble {
        Trouble { title: "The branch was not pushed.".into(), text: text.into(), details: String::new(), ways: Vec::new() }
    }

    #[test]
    fn a_way_of_ones_own_comes_after_those_of_the_failure() {
        let failure = Failure::new(FailureKind::BehindRemote);
        let trouble = trouble_of("The tags were not pushed.", &failure, &[(WayOut::Pull, nothing())], Some(("Do not send it", nothing())));
        let words: Vec<_> = trouble.ways.iter().map(|(words, _)| *words).collect();
        assert_eq!(words, ["Pull", "Do not send it"]);
    }

    #[test]
    fn the_last_banner_is_shown_and_what_lasts_comes_back() {
        let mut notices = Notices::default();
        notices.show(Banner::new(Kind::Warning, "Not saved.").about("unsaved"));
        notices.show(Banner::new(Kind::Done, "Merged a & <b>b</b>.").with_action("Undo", nothing()));
        let shown = notices.shown();
        assert_eq!((shown.banner_text.as_str(), shown.banner_action.as_str()), ("Merged a & <b>b</b>.", "Undo"));
        notices.show(Banner::new(Kind::Done, "Rebased."));
        assert_eq!(notices.banners.len(), 2, "one that ended takes the place of the one before");
        notices.show(Banner::new(Kind::Warning, "Still not saved.").about("unsaved"));
        assert_eq!((notices.banners.len(), notices.shown().banner_text.as_str()), (1, "Still not saved."));
    }

    #[test]
    fn they_do_not_pile_up() {
        let mut notices = Notices::default();
        for number in 0..50 {
            notices.show(Banner::new(Kind::Problem, number.to_string()));
        }
        assert_eq!((notices.banners.len(), notices.shown().banner_text.as_str()), (WAITING, "49"));
    }

    #[test]
    fn troubles_come_one_after_the_other_and_each_once() {
        let mut notices = Notices::default();
        for text in ["Offline.", "Offline.", "No room."] {
            notices.fail(trouble(text));
        }
        assert_eq!((notices.troubles.len(), notices.shown().text.as_str()), (2, "Offline."));
        notices.troubles.pop_front();
        assert_eq!(notices.shown().text, "No room.");
        notices.troubles.pop_front();
        assert!(!notices.shown().has_trouble);
    }

    #[test]
    fn only_ways_that_somebody_can_go_are_offered_the_best_first() {
        let failure = Failure::new(FailureKind::NoPermission);
        let ways = [(WayOut::SignIn, nothing()), (WayOut::Pull, nothing()), (WayOut::Fork, nothing())];
        let words: Vec<_> = offered(&failure, &ways).into_iter().map(|(words, _)| words).collect();
        assert_eq!(words, ["Fork this repository…", "Sign in…"]);
        assert!(offered(&failure, &[]).is_empty());
    }

    /// The only test that uses the one of the app.
    #[test]
    fn a_way_out_is_gone_when_the_dialog_is_closed() {
        let (gone, went) = std::sync::mpsc::channel();
        let act: Act = Arc::new(move || gone.send(()).unwrap());
        failed("It was not pushed.", &Failure::with_details(FailureKind::BehindRemote, "! [rejected]"), &[(WayOut::Pull, act)]);
        failed("It was not pushed.", &Failure::new(FailureKind::Cancelled), &[]);
        failed_in_background("It was not fetched.", &Failure::new(FailureKind::Offline), &[]);
        let shown = shown();
        assert_eq!((shown.details.as_str(), shown.ways, shown.banner_text.as_str()), ("! [rejected]", vec!["Pull"], ""));
        close_trouble(Some(0));
        assert_eq!(went.try_iter().count(), 1);
        close_trouble(Some(0));
        assert!(!super::shown().has_trouble && went.try_recv().is_err());
    }
}
