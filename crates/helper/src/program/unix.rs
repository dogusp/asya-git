//! Linux and macOS: a socket.

use std::{
    ffi::OsStr,
    fs::File,
    io,
    os::{
        fd::AsFd as _,
        unix::{ffi::OsStrExt as _, net::UnixStream, process::parent_id},
    },
};

pub(super) type Connection = UnixStream;

pub(super) fn connect(address: &OsStr) -> io::Result<Connection> {
    UnixStream::connect(address)
}

/// The input without the buffer of the standard library, which is not wiped.
pub(super) fn input() -> io::Result<File> {
    Ok(io::stdin().as_fd().try_clone_to_owned()?.into())
}

/// The output, likewise.
pub(super) fn output() -> io::Result<File> {
    Ok(io::stdout().as_fd().try_clone_to_owned()?.into())
}

pub(super) fn bytes(argument: &OsStr) -> Vec<u8> {
    argument.as_bytes().to_vec()
}

/// The program that asks: `ssh` starts its askpass itself, without a shell between.
#[allow(clippy::unnecessary_wraps, reason = "Windows does not tell")]
pub(super) fn asker() -> Option<u32> {
    Some(parent_id())
}
