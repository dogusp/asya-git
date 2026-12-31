//! The engine of Asya for Git. It runs the real `git` program and reads what it says; it never touches the files under `.git` itself.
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

mod bytes;
mod failure;
mod open;
mod read;
mod run;
mod trust;

pub use failure::{content_is_missing, without_secrets};
pub use open::{Found, Layout, ObjectFormat, Repository};
pub use read::{
    Compared, ConfigKey, ConfigKeyError, Content, DiffOptions, FileChange, Identity, MergePreview, ReadDiff, Refs, STASH_MARK, Scope, Seen,
    Setting, Source, StatusRead, Wanted,
};
pub use run::{Asking, Git, Install, Version};
pub use trust::{Program, Programs, Starts};
