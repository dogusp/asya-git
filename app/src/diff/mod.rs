//! The diff view, of which the window has one for each place that shows changes (docs/DESIGN.md §3). Here is all that it decides, without Qt;
//! `bridge/diff_list.rs` shows it to QML.
//!
//! Who has a list of files says with [`show`] which of them is looked at. The view hears it, asks the core and drops what comes for another one.

mod about;
mod drawn;
pub(crate) mod pictures;
mod sheet;
#[cfg(test)]
mod tests;

use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
};

use asya_for_git_core::{Compared, Repo, Wanted};

pub(crate) use self::{
    about::{About, State, about, failed, no_diff, size},
    drawn::RowShown,
    sheet::{Change, Choice, MORE, Sheet, hidden_words, numbers},
};
use crate::{
    commands::{CommandId, State as CommandState},
    desk,
    hub::Hub,
    open,
};

/// Where a diff stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Spot {
    /// In the tab "Changes". Only here lines can be chosen.
    Changes,
    /// In the tab "History", also while comparing.
    History,
    /// In the preview of a pull request.
    Preview,
    /// Of the changes that are put aside.
    Stash,
}

impl Spot {
    /// By the name QML has for it.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "changes" => Some(Self::Changes),
            "history" => Some(Self::History),
            "preview" => Some(Self::Preview),
            "stash" => Some(Self::Stash),
            _ => None,
        }
    }
}

/// One file that is looked at.
#[derive(Clone)]
pub struct Target {
    /// Where it is.
    pub repo: Repo,
    /// What is compared.
    pub compared: Compared,
    /// The file.
    pub file: Wanted,
}

impl Target {
    /// Whether it is the same file between the same states; what is in it may be another.
    pub(crate) fn is_same(&self, other: &Self) -> bool {
        self.repo.id() == other.repo.id()
            && self.repo.folder() == other.repo.folder()
            && self.compared == other.compared
            && self.file.path == other.file.path
    }
}

static SHOWN: Mutex<Option<HashMap<Spot, Target>>> = Mutex::new(None);
static NEWS: Hub<Spot> = Hub::new();

/// Shows a file there, or none. The file that is there already is read again and keeps its place: after every change of the status, and after every
/// change of what is chosen.
pub fn show(spot: Spot, target: Option<Target>) {
    {
        let mut shown = SHOWN.lock().unwrap_or_else(PoisonError::into_inner);
        let shown = shown.get_or_insert_default();
        match target {
            Some(target) => drop(shown.insert(spot, target)),
            None => drop(shown.remove(&spot)),
        }
    }
    NEWS.tell(&spot);
    desk::set_commands([(CommandId::Find, find())]);
}

/// Whether "Find" makes sense: it searches in a file that is shown.
pub(crate) fn find() -> CommandState {
    let repo = open::repo();
    let is_shown = repo.as_ref().is_some_and(|repo| {
        let shown = SHOWN.lock().unwrap_or_else(PoisonError::into_inner);
        shown.as_ref().is_some_and(|shown| shown.values().any(|target| target.repo.id() == repo.id()))
    });
    find_in(repo.is_some(), is_shown)
}

fn find_in(is_open: bool, is_shown: bool) -> CommandState {
    match (is_open, is_shown) {
        (true, true) => CommandState::on(),
        (true, false) => CommandState::off("No file is shown"),
        (false, _) => CommandState::off("Open a repository first"),
    }
}

/// What is to be shown there.
pub(crate) fn target(spot: Spot) -> Option<Target> {
    SHOWN.lock().unwrap_or_else(PoisonError::into_inner).as_ref()?.get(&spot).cloned()
}

/// Tells of each place that has another file, or has to be read again.
pub(crate) fn news() -> &'static Hub<Spot> {
    &NEWS
}
