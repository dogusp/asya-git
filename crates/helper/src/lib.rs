//! How `git` and `ssh` ask Asya for Git (docs/ARCHITECTURE.md §7).
//!
//! `git` starts the small program `asya-for-git-helper` as its credential helper and as `GIT_ASKPASS`, `ssh` as `SSH_ASKPASS`. The program tells the app
//! what was asked and prints the answer; it decides nothing. That half is [`program`].
//!
//! The app's half is a [`Desk`]. For each run of `git` it hands out a [`Run`] with an address and a key of its own, which go into the
//! environment of that run as [`ADDRESS`] and [`KEY`], and with the settings that make `git` ask us for the account's own server and nobody
//! else for it. The run then brings [`Event`]s: a [`Question`] to answer, or what became of a sign-in. When the [`Run`] is dropped its key
//! counts no longer and its open questions end.
//!
//! What `git` and `ssh` ask with comes from repositories and servers. It is recognised strictly or shown as plain text, and only text whose
//! hidden characters were made visible leaves this crate.

mod credential;
mod desk;
#[cfg(fuzzing)]
#[doc(hidden)]
pub mod fuzzing;
mod key_file;
pub mod program;
mod prompt;
mod rule;
mod ssh;
mod wire;

pub use desk::{About, Answer, Desk, Event, Question, Run, WrongAnswer};
pub use key_file::KeyFile;
pub use prompt::UnknownHost;
pub use rule::NoSetting;
pub use ssh::Ssh;

/// The variable with the address of the app: a socket, or the name of a pipe on Windows.
pub const ADDRESS: &str = "ASYA_FOR_GIT_ADDRESS";
/// The variable with the key of the run. It opens the app for that one run, for as many questions as `git` has, and counts no longer when the run ends.
pub const KEY: &str = "ASYA_FOR_GIT_KEY";
/// The variable with the user's own askpass program, if they have one: `GIT_ASKPASS`, else `core.askPass`, else `SSH_ASKPASS`, as `git` looks for it. It is
/// started for a server that is not the account's, as it would be in the terminal.
pub const OWN_ASKPASS: &str = "ASYA_FOR_GIT_OWN_ASKPASS";
