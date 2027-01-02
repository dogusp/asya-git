//! What the app remembers from one start to the next: the list of repositories, who is signed in, how the window stood.

mod account;
mod repository;

use std::{collections::HashSet, path::Path};

use asya_for_git_model::{Account, AccountId, RepositoryId};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use self::{
    account::{AccountChoice, SavedAccount},
    repository::{Draft, ForkUse, NewTag, SavedRepository, Trust},
};
use crate::{
    file::Paper,
    kept::{List, Other},
    migrate::{self, Fields, Step},
    moment::Moment,
    notice::Document,
};

/// The highest number for a repository: the largest that every program that reads JSON holds exactly. An entry with a higher one is not read.
const HIGHEST: u64 = (1 << 53) - 1;
/// So many notifications are remembered. The services' lists the app asks for are shorter.
const TOLD_MOST: usize = 1_000;

/// What the app remembers.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// The number of the next repository. It only grows, so that no number means another repository later.
    next_repository: u64,
    repositories: List<SavedRepository>,
    accounts: List<SavedAccount>,
    last_opened: Option<RepositoryId>,
    /// Where the window stood.
    pub window: WindowPlace,
    /// How wide its parts are.
    pub panes: Panes,
    told: Vec<String>,
    #[serde(flatten)]
    other: Other,
}

/// Where the window stood.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowPlace {
    /// Its width, while it is neither maximised nor full screen.
    pub width: u32,
    /// Its height then.
    pub height: u32,
    /// Its corner on the screen, where the system tells: Wayland does not.
    pub corner: Option<(i32, i32)>,
    /// Whether it filled the screen.
    pub maximised: bool,
    /// Whether it was full screen.
    pub full_screen: bool,
    #[serde(flatten)]
    other: Other,
}

impl Default for WindowPlace {
    fn default() -> Self {
        Self { width: 1280, height: 800, corner: None, maximised: false, full_screen: false, other: Other::default() }
    }
}

/// How wide the parts of the window are.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Panes {
    /// The sidebar with changes and history.
    pub sidebar: u32,
    /// The files of a commit.
    pub commit_files: u32,
    /// The repository in the toolbar.
    pub repository: u32,
    /// The worktree in the toolbar.
    pub worktree: u32,
    /// The branch in the toolbar.
    pub branch: u32,
    #[serde(flatten)]
    other: Other,
}

impl Default for Panes {
    fn default() -> Self {
        Self { sidebar: 280, commit_files: 250, repository: 280, worktree: 230, branch: 230, other: Other::default() }
    }
}

impl State {
    /// The repositories, in the order they were added.
    #[must_use]
    pub fn repositories(&self) -> &[SavedRepository] {
        &self.repositories
    }

    /// One of them.
    #[must_use]
    pub fn repository(&self, id: RepositoryId) -> Option<&SavedRepository> {
        self.repositories.iter().find(|repository| repository.id() == id)
    }

    /// One of them, to change it.
    pub fn repository_mut(&mut self, id: RepositoryId) -> Option<&mut SavedRepository> {
        self.repositories.iter_mut().find(|repository| repository.id() == id)
    }

    /// Puts `folder` into the list. One that is there already stays what it is.
    pub fn add_repository(&mut self, folder: &Path) -> RepositoryId {
        if let Some(there) = self.repositories.iter().find(|repository| repository.folder == folder) {
            return there.id();
        }
        let id = self.new_id();
        self.repositories.push(SavedRepository::new(id, folder.to_owned()));
        id
    }

    /// Takes a repository from the list, with all that was remembered of it. Its folder is not touched.
    pub fn remove_repository(&mut self, id: RepositoryId) -> Option<SavedRepository> {
        let place = self.repositories.iter().position(|repository| repository.id() == id)?;
        if self.last_opened == Some(id) {
            self.last_opened = None;
        }
        Some(self.repositories.remove(place))
    }

    /// The repository that was open last.
    #[must_use]
    pub fn last_opened(&self) -> Option<RepositoryId> {
        self.last_opened
    }

    /// Remembers that a repository was opened now. False if it is not in the list.
    pub fn open_repository(&mut self, id: RepositoryId, now: Moment) -> bool {
        let Some(repository) = self.repository_mut(id) else { return false };
        repository.opened = Some(now);
        self.last_opened = Some(id);
        true
    }

    /// Who is signed in, in the order they came.
    #[must_use]
    pub fn accounts(&self) -> &[SavedAccount] {
        &self.accounts
    }

    /// Remembers an account, or what is new about it.
    pub fn put_account(&mut self, account: Account) {
        match self.accounts.iter_mut().find(|saved| saved.account.id == account.id) {
            Some(saved) => saved.account = account,
            None => self.accounts.push(account.into()),
        }
    }

    /// Forgets an account, also where a repository had chosen it.
    pub fn remove_account(&mut self, id: &AccountId) {
        self.accounts.retain(|saved| saved.account.id != *id);
        for repository in self.repositories.iter_mut() {
            if repository.account.as_ref().is_some_and(|choice| choice.id == *id) {
                repository.account = None;
            }
        }
    }

    /// Remembers that the user was told of `event`. True if it is new and is to be told. What `event` says is up to the caller, as long as
    /// the same thing gives the same words; it must have nothing in it that nobody else may read.
    pub fn tell_once(&mut self, event: &str) -> bool {
        if self.told.iter().any(|told| told == event) {
            return false;
        }
        self.told.push(event.to_owned());
        let too_many = self.told.len().saturating_sub(TOLD_MOST);
        self.told.drain(..too_many);
        true
    }

    fn new_id(&mut self) -> RepositoryId {
        let id = self.next_repository.max(1);
        if id <= HIGHEST {
            self.next_repository = id + 1;
            return RepositoryId(id);
        }
        // Only a changed file gets here. A number above would not be read again, so one that nobody has is taken.
        let used: HashSet<u64> = self.used_ids().collect();
        RepositoryId((1..=HIGHEST).find(|id| !used.contains(id)).unwrap_or(HIGHEST))
    }

    /// The numbers in the list, also of entries that could not be read.
    fn used_ids(&self) -> impl Iterator<Item = u64> {
        let unread = self.repositories.unread().iter().filter_map(|entry| entry.get("id")?.as_u64());
        self.repositories.iter().map(|repository| repository.id().0).chain(unread)
    }

    /// Puts right what only a changed or damaged file can have: a number that was used and would be given again, or that two have.
    fn mend(&mut self) {
        let used = self.used_ids().filter(|&id| id <= HIGHEST).max();
        // A number out of all measure can't have been reached by counting.
        let next = if self.next_repository > HIGHEST { 0 } else { self.next_repository };
        self.next_repository = next.max(used.map_or(1, |id| id + 1));
        let mut seen = HashSet::new();
        for place in 0..self.repositories.len() {
            if !seen.insert(self.repositories[place].id()) {
                let id = self.new_id();
                self.repositories[place].renumber(id);
                seen.insert(id);
            }
        }
        self.last_opened = self.last_opened.filter(|&id| self.repository(id).is_some());
    }
}

impl Paper for State {
    const DOCUMENT: Document = Document::State;
    const STEPS: &'static [Step] = migrate::STATE;

    fn read(fields: Fields) -> Option<(Self, Vec<String>)> {
        let mut state: Self = serde_json::from_value(Value::Object(fields)).ok()?;
        state.mend();
        let lists = [("repositories", state.repositories.unread().len()), ("accounts", state.accounts.unread().len())];
        let strange = lists.into_iter().filter(|(_, count)| *count > 0).map(|(list, count)| format!("{list} ({count})")).collect();
        Some((state, strange))
    }
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
