//! Unix, where only the tests run it: Ctrl+C in the terminal doesn't reach the app.

use std::{
    ffi::OsString,
    io,
    os::unix::process::CommandExt as _,
    path::Path,
    process::{Command, Stdio},
};

pub(crate) fn start_apart(app: &Path, words: &[OsString]) -> io::Result<()> {
    let mut command = Command::new(app);
    command.args(words).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0);
    command.spawn().map(drop)
}
