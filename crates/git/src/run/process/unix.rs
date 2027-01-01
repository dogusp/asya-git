//! Linux and macOS: git in a session of its own.
//!
//! A session has no terminal, so nothing git starts can ask for a password in the terminal the app was started from, or stop there. It is
//! a process group too, so a signal reaches the hooks, `ssh` and whatever else runs for git.

use std::{os::unix::fs::PermissionsExt as _, path::Path};

use process_wrap::tokio::{ChildWrapper, CommandWrap, ProcessSession};
use rustix::io::Errno;
use rustix::process::{Pid, test_kill_process, test_kill_process_group};
use tokio::process::Command;

/// The number POSIX gives it.
const SIGTERM: i32 = 15;

pub(crate) fn prepare(command: Command) -> CommandWrap {
    let mut command = CommandWrap::from(command);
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
