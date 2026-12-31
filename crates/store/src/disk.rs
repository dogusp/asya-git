//! The few things the store does with files, behind one trait, so that the tests can cut it off at every step.

use std::{
    any::Any,
    fs::{self, File, TryLockError},
    io::{self, Write as _},
    path::{Path, PathBuf},
};

#[cfg(not(windows))]
#[path = "disk/unix.rs"]
mod here;
#[cfg(windows)]
#[path = "disk/windows.rs"]
mod here;

/// Held as long as this program writes a file.
pub(crate) type Lock = Box<dyn Any + Send>;

pub(crate) trait Disk: Send + Sync + 'static {
    /// Where a file really is, if it is a link: files of settings are often kept elsewhere that way. One that is not there yet is where it is
    /// named. Fails for a link that leads nowhere, as with a drive that is not connected now: what it leads to must not be replaced.
    fn real(&self, file: &Path) -> io::Result<PathBuf>;

    fn read(&self, file: &Path) -> io::Result<Vec<u8>>;

    fn is_there(&self, file: &Path) -> bool;

    /// Makes a folder with all above it, for the user alone.
    fn create_folder(&self, folder: &Path) -> io::Result<()>;

    /// Makes a new file for the user alone. Something that is there already is an error, a link too.
    fn create(&self, file: &Path) -> io::Result<Box<dyn NewFile>>;

    /// Puts a file into the place of another.
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()>;

    fn remove(&self, file: &Path) -> io::Result<()>;

    /// Waits until the names in a folder are on the disk.
    fn sync_folder(&self, folder: &Path) -> io::Result<()>;

    /// None: another program holds it.
    fn lock(&self, file: &Path) -> io::Result<Option<Lock>>;
}

pub(crate) trait NewFile {
    fn write(&mut self, bytes: &[u8]) -> io::Result<()>;

    /// Waits until its content is on the disk.
    fn sync(&mut self) -> io::Result<()>;
}

/// The system's own.
pub(crate) struct RealDisk;

impl Disk for RealDisk {
    fn real(&self, file: &Path) -> io::Result<PathBuf> {
        match fs::canonicalize(file) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if self.is_there(file) {
                    Err(io::Error::new(io::ErrorKind::NotFound, "it is a link that leads nowhere"))
                } else {
                    Ok(file.to_owned())
                }
            }
            found => found,
        }
    }

    fn read(&self, file: &Path) -> io::Result<Vec<u8>> {
        fs::read(file)
    }

    fn is_there(&self, file: &Path) -> bool {
        fs::symlink_metadata(file).is_ok()
    }

    fn create_folder(&self, folder: &Path) -> io::Result<()> {
        here::create_folder(folder)
    }

    fn create(&self, file: &Path) -> io::Result<Box<dyn NewFile>> {
        Ok(Box::new(here::create(file)?))
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        fs::rename(from, to)
    }

    fn remove(&self, file: &Path) -> io::Result<()> {
        fs::remove_file(file)
    }

    fn sync_folder(&self, folder: &Path) -> io::Result<()> {
        here::sync_folder(folder)
    }

    fn lock(&self, file: &Path) -> io::Result<Option<Lock>> {
        let file = here::open_lock(file)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Box::new(file))),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }
}

impl NewFile for File {
    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.write_all(bytes)
    }

    fn sync(&mut self) -> io::Result<()> {
        self.sync_all()
    }
}
