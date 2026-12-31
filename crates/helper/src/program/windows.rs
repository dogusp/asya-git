//! Windows: a named pipe.

use std::{
    ffi::{OsStr, OsString},
    fs::{File, OpenOptions},
    io,
    os::windows::{fs::OpenOptionsExt as _, io::AsHandle as _},
    thread::sleep,
    time::Duration,
};

/// `ERROR_PIPE_BUSY`: another question is just being taken.
const BUSY: i32 = 231;
/// `SECURITY_IDENTIFICATION`: whoever is at the other end may see who we are, but not act in our name.
const IDENTIFICATION: u32 = 0x0001_0000;

pub(super) type Connection = File;

/// `address` is only the name of the pipe. Its whole path begins with backslashes, which the programs of Git for Windows that come between
/// could take for a path of theirs and change.
pub(super) fn connect(address: &OsStr) -> io::Result<Connection> {
    if address.to_string_lossy().contains(['\\', '/']) {
        return Err(io::ErrorKind::InvalidFilename.into());
    }
    let mut path = OsString::from(r"\\.\pipe\");
    path.push(address);
    loop {
        match OpenOptions::new().read(true).write(true).security_qos_flags(IDENTIFICATION).open(&path) {
            // Whoever waits for us has the limit.
            Err(error) if error.raw_os_error() == Some(BUSY) => sleep(Duration::from_millis(20)),
            done => return done,
        }
    }
}

/// The input without the buffer of the standard library, which is not wiped.
pub(super) fn input() -> io::Result<File> {
    Ok(io::stdin().as_handle().try_clone_to_owned()?.into())
}

/// The output, likewise.
pub(super) fn output() -> io::Result<File> {
    Ok(io::stdout().as_handle().try_clone_to_owned()?.into())
}

pub(super) fn bytes(argument: &OsStr) -> Vec<u8> {
    argument.to_string_lossy().into_owned().into_bytes()
}

pub(super) fn asker() -> Option<u32> {
    None
}
