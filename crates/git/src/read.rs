//! Asking a repository. Every parser is a pure function on the bytes git wrote.

mod compare;
pub(crate) mod config;
mod content;
mod diff;
#[cfg(fuzzing)]
pub(crate) mod fuzzing;
mod log;
mod looked;
mod merge;
mod refs;
mod remotes;
mod running;
mod stashes;
mod status;
mod worktrees;

pub use compare::{Compared, FileChange};
pub use config::{ConfigKey, ConfigKeyError, Identity, Scope, Setting};
pub use content::{Content, Source};
pub use diff::{DiffOptions, ReadDiff, Seen, Wanted};
pub use looked::Looked;
pub use merge::MergePreview;
pub use refs::Refs;
pub use stashes::STASH_MARK;
pub(crate) use stashes::parse_paths;
pub use status::StatusRead;
