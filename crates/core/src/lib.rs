//! Everything of Asya for Git but its window: the only way from the interface to a repository or a service (docs/ARCHITECTURE.md §3 and §4).
//!
//! - [`Core`] is the app: the list of repositories, accounts, cloning, questions of `git`.
//! - [`Repo`] is one that is open. What it is asked are async methods; what changes it is a [`Command`] for [`Repo::run`].
//! - [`Event`]s say what is another than before. Whoever shows it asks again.
//!
//! Nothing here knows Qt. Everything runs inside a Tokio runtime, and what is not `async` answers from memory, so that it can be asked on the
//! thread that draws. `README.md` beside this crate says which screen uses what.

mod app;
mod arrival;
mod branches;
mod changes;
mod command;
mod diff_view;
mod doing;
mod event;
mod faces;
mod list;
mod outside;
mod own_settings;
mod parts;
mod polling;
mod possible;
mod press;
mod questions;
mod reaching;
mod reading;
mod repo;
mod reruns;
mod rules;
mod said;
mod selection;
mod services;
mod toolbar;
mod turns;
mod version;
mod watching;

/// The tests in `tests/common` speak of this crate by its name, and the tests in here use them too.
#[cfg(test)]
extern crate self as asya_for_git_core;
#[cfg(test)]
#[path = "../tests/common/mod.rs"]
mod common;

use std::sync::{Mutex, MutexGuard, PoisonError};

pub use asya_for_git_auth::{Client, Kept, Revoked, Server, Stop, callback_address};
pub use asya_for_git_diff::{Class, Expand, Mark as HiddenMark, MarkKind, Match, Matches, Place as DiffPlace, Side as DiffSide, View};
pub use asya_for_git_git::{
    Ahead, Carry, Checkout, CloneRequest, Compared, ConfigKey, Delete, FileChange, Git, Identity, Ignored, Install, KeptFile, KeptFrom,
    KeptKind, KeptWork, Leaving, LockFile, MergeKind, MergePreview, NewRepository as NewLocalRepository, Program, Pull, PullBranch,
    ReadDiff, ResetKind, Scope, SeenChanges, Setting, Side, Starts, Step, Switch, Takes, Undo, UndoState, Wanted,
};
pub use asya_for_git_helper::{About, KeyFile, UnknownHost};
pub use asya_for_git_services::{Checks, Mark as PageMark, Page, Picture, Place, Talk};

pub use self::{
    app::{Added, Core, Opening, TrustQuestion},
    arrival::Arrival,
    branches::{BranchList, BranchRow, Branches},
    changes::{ChangeFilter, ChangeRow, Changes},
    command::{Ask, Command, CommitOptions, Done, Note, Outcome, Waiting},
    diff_view::{DiffCell, DiffLook, DiffRow, DiffView},
    event::{Event, Part},
    list::{Marks, RepositoryGroup, RepositoryRow},
    own_settings::OwnSettings,
    parts::{Parts, Shelf, Tell, Trash},
    polling::News,
    possible::{Action, Possible},
    press::Seen,
    questions::Reply,
    reading::{CommitRow, DiffWish, History, HistoryOf, LastCommit, Pictures, Pushed, Replaced},
    repo::{Repo, Running},
    selection::Tick,
    services::{ForkedFrom, Publish, SigningIn},
    toolbar::RemoteButton,
    version::{NewVersion, Versions},
};

/// What is behind a lock is whole at any time, so one that fell over while it held it does no harm.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
