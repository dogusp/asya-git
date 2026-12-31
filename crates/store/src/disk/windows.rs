//! Files on Windows: the user's own folder is closed to others, and what is made in it takes its rights over.

use std::{
    fs::{File, OpenOptions},
    io,
    path::Path,
};

pub(super) fn create_folder(folder: &Path) -> io::Result<()> {
    std::fs::create_dir_all(folder)
}

pub(super) fn create(file: &Path) -> io::Result<File> {
    OpenOptions::new().write(true).create_new(true).open(file)
}

pub(super) fn open_lock(file: &Path) -> io::Result<File> {
    OpenOptions::new().write(true).create(true).truncate(false).open(file)
}

/// Windows has no such thing: NTFS keeps its names by a journal of its own.
#[allow(clippy::unnecessary_wraps, reason = "it can fail on the other systems")]
pub(super) fn sync_folder(_folder: &Path) -> io::Result<()> {
    Ok(())
}
