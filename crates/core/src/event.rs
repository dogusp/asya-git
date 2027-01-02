//! What the core tells by itself. An event says what changed and not what it is now: whoever shows it asks again, and only if it is on the screen.

use asya_for_git_helper::About;
use asya_for_git_model::{AccountId, Failure, Progress, RepositoryId};

use crate::News;

/// A part of a repository that is another than before.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Part {
    /// The changed files, what is checked out, what waits: [`Repo::status`](crate::Repo::status). Also which files and lines are chosen.
    Status,
    /// Branches, tags, the history, stashes and the other worktrees.
    Refs,
    /// The remotes or another setting.
    Settings,
    /// What the service tells: pull requests, checks.
    Service,
}

/// Something happened.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// The list of repositories, or what stands beside one of them.
    List,
    /// Who is signed in.
    Accounts,
    /// This part of an open repository.
    Changed(RepositoryId, Part),
    /// What the user asked for in this repository began, went on or ended: [`Repo::running`](crate::Repo::running).
    Running(RepositoryId),
    /// How far a clone is; it has no repository yet. The number is the one [`Core::clone_repository`](crate::Core::clone_repository) was given.
    Cloning(u64, Progress),
    /// The repository would start something the user has not agreed to. Nothing more is read until it was opened again with
    /// [`Core::open`](crate::Core::open).
    TrustNeeded(RepositoryId),
    /// Its folder is gone.
    Gone(RepositoryId),
    /// `git` or `ssh` asks the user something. The answer goes to [`Core::answer`](crate::Core::answer) with this number.
    Asked {
        /// Its number.
        number: u64,
        /// The repository it is for; none for a clone.
        repository: Option<RepositoryId>,
        /// What is asked. Every text in it is to be shown as plain text.
        about: About,
    },
    /// Nobody waits for the answer to this question any more: its dialog closes.
    AskedNoMore(u64),
    /// Something new at a pull request of the user's: a notification if the window is not looked at. Each comes once.
    News(News),
    /// A sign-in counts no longer: "Sign in again". Nothing pops up for it.
    SignInAgain(AccountId),
    /// Something nobody asked for did not work. At most a banner.
    Background(Option<RepositoryId>, Failure),
}
