//! Linux and macOS: git in a process group of its own, so that a signal reaches the hooks, `ssh` and whatever else runs for git.
//!
//! Nothing git starts may ask for a password in the terminal the app was started from, or stop there. On Linux the group is a session too, and a session has no terminal. On a Mac only
//! `fork` makes a session with Rust's library, and there `fork` can stand still for ever in a program with several threads: it waits for a lock of `malloc` inside of `libSystem`, and every
//! other thread waits for `fork` (seen at the start of the app on macOS 15, 2027-01-02). A group alone is made by `posix_spawn`, and the app lets go of its terminal itself when it starts
//! (`tty` in `crates/system`).

use std::{os::unix::fs::PermissionsExt as _, path::Path};

#[cfg(target_os = "macos")]
use process_wrap::tokio::ProcessGroup;
#[cfg(not(target_os = "macos"))]
use process_wrap::tokio::ProcessSession;
use process_wrap::tokio::{ChildWrapper, CommandWrap};
use rustix::io::Errno;
use rustix::process::{Pid, test_kill_process, test_kill_process_group};
use tokio::process::Command;

/// The number POSIX gives it.
const SIGTERM: i32 = 15;

pub(crate) fn prepare(command: Command) -> CommandWrap {
    let mut command = CommandWrap::from(command);
    #[cfg(target_os = "macos")]
    command.wrap(ProcessGroup::leader());
    #[cfg(not(target_os = "macos"))]
    command.wrap(ProcessSession);
    command
}

/// Asks git and all it started to end. Git removes its lock files then. Gives whether waiting for that makes sense.
pub(crate) fn ask_to_end(child: &dyn ChildWrapper) -> bool {
    child.signal(SIGTERM).is_ok()
}

/// Whether anything of this group still runs.
pub(crate) fn is_any_left(group: u32) -> bool {
    i32::try_from(group).ok().and_then(Pid::from_raw).is_some_and(|group| test_kill_process_group(group).is_ok())
}

/// Whether a program has this number. One that we may not ask runs as well.
pub(crate) fn runs(number: u32) -> bool {
    let Some(number) = i32::try_from(number).ok().and_then(Pid::from_raw) else { return false };
    !matches!(test_kill_process(number), Err(Errno::SRCH))
}

pub(crate) fn is_program(file: &Path) -> bool {
    file.metadata().is_ok_and(|found| found.is_file() && found.permissions().mode() & 0o111 != 0)
}
