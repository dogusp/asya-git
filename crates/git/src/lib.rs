//! The engine of Asya for Git. It runs the real `git` program and reads what it says; it never writes the files under `.git` itself, but for a lock that the user wants to be rid of.
//!
//! # From a folder to a repository
//! 1. [`Git::find`] finds the program.
//! 2. [`Found::look`] finds the repository a folder belongs to. Git's own check of the owner has passed then.
//! 3. [`Found::programs`] lists what the repository's own configuration and hooks would start or loosen, and files
//!    that lie elsewhere. This reads and starts nothing.
//! 4. [`Found::open`] gives the [`Repository`] if that list is empty or the user agreed to exactly this list. Only a [`Repository`] can be asked for
//!    its status, history and diffs, so nothing of a stranger's repository runs before.
//! 5. After each change the list is made again before the next command. If something was added to it, that command fails with `NotTrusted`, and the
//!    way starts anew at 2.
//!
//! # Running git
//! `run` is the only place that starts it. What goes in as an argument is either a fixed text of this crate or one of the checked types of
//! `asya-for-git-model`; there is no public way to run a command of one's own.
//!
//! Every read may be dropped at any time: git is then stopped and its end is awaited in the background. The oldest Git that is
//! supported is 2.39.
//!
//! # Changing a repository
//! Every change is a method of [`Repository`] or [`Git`] that takes a [`Control`], which stops it. Its future has to be awaited to the end, so that it
//! can tidy up. One runs at a time in a repository. What could get lost is kept first, and [`Repository::undos`] lists what can be taken back.
//! What the user has to decide comes back as an answer or a failure.

mod bytes;
mod failure;
#[cfg(fuzzing)]
#[doc(hidden)]
pub mod fuzzing;
mod ignored;
mod open;
mod operation;
mod owner;
mod read;
mod run;
mod trust;
mod unpushed;

pub use bytes::in_folder;
pub use failure::without_secrets;
pub use ignored::IgnoredPaths;
pub use open::{Found, Layout, ObjectFormat, Repository};
pub use operation::{
    Ahead, Carry, Checkout, CloneRequest, CommitRequest, Committed, Control, Created, Delete, Discarded, Fetched, Gone, Ignored, Joined,
    KeptFile, KeptFrom, KeptKind, KeptWork, Lease, Leaving, LockFile, MergeKind, NewRepository, Part, Picked, Pull, PullBranch, Pulled,
    Push, Removed, ResetKind, SeenChanges, SettledSubmodules, Side, Solved, Step, Switch, Switched, Takes, ToTrash, Trashed, Undo,
    UndoState,
};
pub use read::{
    Compared, ConfigKey, ConfigKeyError, Content, DiffOptions, FileChange, Identity, Looked, MergePreview, ReadDiff, Refs, STASH_MARK,
    Scope, Seen, Setting, Source, StatusRead, Wanted,
};
pub use run::{Asking, Git, Install, Version};
pub use trust::{Program, Programs, Starts};
