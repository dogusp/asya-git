//! One file with its last good copy: how it is read, whatever became of it, and how it is written so that at every moment one of the two is whole.
//!
//! A write goes like this: the last good content goes whole into a new file, which takes the place of the copy; the new content goes whole into a
//! new file, which takes the place of the old one. Each is on the disk before it takes a place. Cut off anywhere, the old or the new is there.

use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

use crate::{
    disk::{Disk, Lock},
    migrate::{self, Fields, Step},
    moment::Moment,
    notice::{Document, Held, Notice, Trouble, Used},
};

const VERSION: &str = "version";

/// What stands in such a file.
pub(crate) trait Paper: Clone + Default + PartialEq + Serialize + DeserializeOwned + Send + Sync + 'static {
    const DOCUMENT: Document;
    /// From the first version to today's.
    const STEPS: &'static [Step];

    /// Reads the fields of today's version, and names what it could not understand. None: this is no such document.
    fn read(fields: Fields) -> Option<(Self, Vec<String>)>;
}

/// The content of a file.
enum Content<T> {
    Good {
        paper: T,
        strange: Vec<String>,
        version: u64,
    },
    /// From a newer version; what can be understood of it, if anything.
    Newer(Option<T>),
    Damaged,
}

/// What became of the copy.
enum Copy<T> {
    Good(T),
    /// With the place it was moved to.
    Damaged(Option<PathBuf>),
    /// It is there, and nothing of it can be used.
    Closed,
    None,
}

impl<T> Copy<T> {
    fn good(self) -> Option<T> {
        if let Self::Good(paper) = self { Some(paper) } else { None }
    }
}

/// A file, its copy, and what is known of them.
pub(crate) struct PaperFile {
    disk: Arc<dyn Disk>,
    document: Document,
    file: PathBuf,
    /// The last good content: what stands in the file, or stood there.
    good: Option<Vec<u8>>,
    /// Whether the copy holds `good`.
    is_copied: bool,
    /// Whether the file holds `good`, and with its name on the disk.
    is_written: bool,
    /// Whether a damaged file still stands at the place of the file.
    is_in_the_way: bool,
    held: Option<Held>,
    lock: Option<Lock>,
    /// The file by its name in the folder, which can be a link.
    named: PathBuf,
    seen: Seen,
}

/// What stood in the file at the start, on which everything in memory builds.
enum Seen {
    /// There was none, and no copy.
    Nothing,
    This(Vec<u8>),
    /// It could not be read.
    Unknown,
}

/// What stands in the file or its copy now.
struct Now<T> {
    /// What memory does not know of. None: it is what was seen at the start.
    other: Option<T>,
    good: Option<Vec<u8>>,
    is_copied: bool,
    version: u64,
}

/// What came out of the first look.
pub(crate) struct Found<T> {
    pub(crate) file: PaperFile,
    pub(crate) paper: T,
    pub(crate) notices: Vec<Notice>,
}

impl PaperFile {
    /// Reads the document in `folder`.
    pub(crate) fn open<T: Paper>(disk: Arc<dyn Disk>, folder: &Path) -> Found<T> {
        if let Err(error) = disk.create_folder(folder) {
            tracing::warn!(document = ?T::DOCUMENT, kind = ?error.kind(), "the folder can't be made");
        }
        let named = folder.join(T::DOCUMENT.file_name());
        let mut notices = Vec::new();
        let (lock, held) = match disk.lock(&beside(&named, "lock")) {
            Ok(Some(lock)) => (Some(lock), None),
            Ok(None) => {
                notices.push(Notice::InUse(T::DOCUMENT));
                (None, Some(Held::InUse))
            }
            // Some file systems have no locks, and in a folder that can't be written to nothing is written over.
            Err(error) => {
                tracing::warn!(document = ?T::DOCUMENT, kind = ?error.kind(), "no lock");
                (None, None)
            }
        };
        let real = disk.real(&named);
        let mut file = Self {
            disk,
            document: T::DOCUMENT,
            file: real.as_ref().unwrap_or(&named).clone(),
            good: None,
            is_copied: false,
            is_written: false,
            is_in_the_way: false,
            held,
            lock,
            named,
            seen: Seen::Unknown,
        };
        let paper = match real {
            Ok(_) => file.read(&mut notices),
            Err(error) => file.do_without(&error, &mut notices),
        };
        Found { file, paper, notices }
    }

    /// Whether something is to be written although nobody changed anything: the file is gone, damaged or of an older version.
    pub(crate) fn is_due(&self) -> bool {
        self.held.is_none() && !self.is_written && (self.good.is_some() || self.is_in_the_way)
    }

    fn read<T: Paper>(&mut self, notices: &mut Vec<Notice>) -> T {
        let bytes = match self.disk.read(&self.file) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return match self.read_copy(notices) {
                    Copy::Good(paper) => {
                        notices.push(Notice::Missing(self.document));
                        paper
                    }
                    Copy::Damaged(kept) => {
                        notices.push(Notice::Damaged { document: self.document, kept, kept_copy: None, used: Used::Defaults });
                        T::default()
                    }
                    Copy::None => {
                        self.seen = Seen::Nothing;
                        T::default()
                    }
                    Copy::Closed => T::default(),
                };
            }
            Err(error) => return self.do_without(&error, notices),
        };
        self.seen = Seen::This(bytes.clone());
        match parse(&bytes, T::STEPS) {
            Content::Good { paper, strange, version } => {
                if !strange.is_empty() {
                    notices.push(Notice::NotUnderstood(self.document, strange));
                }
                self.is_written = version == migrate::newest(T::STEPS);
                if !self.is_written {
                    self.keep_older(version, &bytes);
                }
                self.good = Some(bytes);
                paper
            }
            Content::Newer(paper) => {
                self.hold(Held::Newer);
                notices.push(Notice::Newer(self.document));
                paper.unwrap_or_default()
            }
            Content::Damaged => {
                self.is_in_the_way = true;
                let kept = if self.held.is_none() { self.set_aside().ok() } else { None };
                let copy = self.read_copy(notices);
                let kept_copy = if let Copy::Damaged(kept) = &copy { kept.clone() } else { None };
                let copy = copy.good();
                let used = if copy.is_some() { Used::Copy } else { Used::Defaults };
                notices.push(Notice::Damaged { document: self.document, kept, kept_copy, used });
                copy.unwrap_or_default()
            }
        }
    }

    /// The file is there and can't be read: its copy is used, and nothing is written.
    fn do_without<T: Paper>(&mut self, error: &io::Error, notices: &mut Vec<Notice>) -> T {
        self.hold(Held::Unreadable);
        notices.push(Notice::Unreadable(self.document, error.to_string()));
        self.read_copy(notices).good().unwrap_or_default()
    }

    fn read_copy<T: Paper>(&mut self, notices: &mut Vec<Notice>) -> Copy<T> {
        let place = self.copy();
        let bytes = match self.disk.read(&place) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Copy::None,
            Err(error) => {
                self.hold(Held::Unreadable);
                // One sentence is enough if the file can't be read either.
                if !notices.iter().any(|notice| matches!(notice, Notice::Unreadable(..))) {
                    notices.push(Notice::Unreadable(self.document, format!("its last good copy can't be opened ({error})")));
                }
                return Copy::Closed;
            }
        };
        match parse(&bytes, T::STEPS) {
            Content::Good { paper, .. } => {
                self.good = Some(bytes);
                self.is_copied = true;
                Copy::Good(paper)
            }
            Content::Newer(paper) => {
                self.hold(Held::Newer);
                notices.push(Notice::Newer(self.document));
                paper.map_or(Copy::Closed, Copy::Good)
            }
            Content::Damaged if self.held.is_some() => Copy::Damaged(None),
            Content::Damaged => {
                let kept = self.free_name(&place);
                let moved = self.disk.rename(&place, &kept);
                Copy::Damaged(moved.is_ok().then_some(kept))
            }
        }
    }

    /// The first reason stays: whoever does not hold the file has no say in it.
    fn hold(&mut self, reason: Held) {
        self.held.get_or_insert(reason);
    }

    /// Whether there is a reason not to write.
    pub(crate) const fn is_held(&self) -> bool {
        self.held.is_some()
    }

    /// Whether the reason not to write can go away while the app runs.
    pub(crate) fn may_come_free(&self) -> bool {
        matches!(self.held, Some(Held::InUse | Held::Unreadable))
    }

    /// Looks whether the file can be written by now. Something else in it than at the start is never written over: `take` gets it and says whether
    /// memory has it now. If it has not, because the user changed something meanwhile, the file stays held.
    pub(crate) fn try_again<T: Paper>(&mut self, take: impl FnOnce(T) -> bool) {
        if !self.may_come_free() {
            return;
        }
        let lock = if self.held == Some(Held::InUse) {
            match self.disk.lock(&beside(&self.named, "lock")) {
                Ok(Some(lock)) => Some(lock),
                _ => return,
            }
        } else {
            self.lock.take()
        };
        let before = self.file.clone();
        let found = self.disk.real(&self.named).ok().and_then(|real| {
            self.file = real;
            self.look::<T>()
        });
        // Without the lock of another one's file nothing is kept: that one may come back.
        let is_ours = self.held == Some(Held::Unreadable);
        let Some(Now { other, good, is_copied, version }) = found else {
            self.file = before;
            self.lock = lock.filter(|_| is_ours);
            return;
        };
        if !other.is_none_or(take) {
            self.file = before;
            self.lock = lock.filter(|_| is_ours);
            return;
        }
        self.held = None;
        self.lock = lock;
        // A damaged file that stood there at the start is gone: this one could be read.
        self.is_in_the_way = false;
        self.is_written = good.is_some() && !is_copied && version == migrate::newest(T::STEPS);
        if let Some(bytes) = good.as_ref().filter(|_| !is_copied && !self.is_written) {
            self.keep_older(version, bytes);
        }
        self.good = good;
        self.is_copied = is_copied;
        tracing::info!(document = ?self.document, "the file can be written again");
    }

    /// Reads without changing anything. None: it is still nothing to write over.
    fn look<T: Paper>(&self) -> Option<Now<T>> {
        let (bytes, is_copied) = match self.disk.read(&self.file) {
            Ok(bytes) => (bytes, false),
            Err(error) if error.kind() == io::ErrorKind::NotFound => match self.disk.read(&self.copy()) {
                Ok(bytes) => (bytes, true),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    // Nothing is there that could be lost.
                    return Some(Now { other: None, good: None, is_copied: false, version: migrate::newest(T::STEPS) });
                }
                Err(_) => return None,
            },
            Err(_) => return None,
        };
        let Content::Good { paper, version, .. } = parse::<T>(&bytes, T::STEPS) else { return None };
        let is_known = match &self.seen {
            Seen::This(seen) => *seen == bytes,
            // What was read from the copy at the start.
            Seen::Unknown => self.good.as_ref() == Some(&bytes),
            Seen::Nothing => false,
        };
        Some(Now { other: (!is_known).then_some(paper), good: Some(bytes), is_copied, version })
    }

    /// Before the first write in the new form, the old one is kept for the case that somebody goes back to the older version.
    fn keep_older(&self, version: u64, bytes: &[u8]) {
        let kept = beside(&self.file, &format!("version-{version}"));
        if self.held.is_some() || self.disk.is_there(&kept) {
            return;
        }
        if let Err(error) = self.put(bytes, &kept) {
            tracing::warn!(document = ?self.document, kind = ?error.kind(), "the older version could not be kept");
        }
    }

    /// Writes `paper`, unless it stands there already.
    pub(crate) fn write<T: Paper>(&mut self, paper: &T) -> Result<(), Trouble> {
        if let Some(held) = self.held {
            return Err(held.into());
        }
        let bytes = render(paper).map_err(|error| Trouble::Other(error.to_string()))?;
        self.write_bytes(bytes).map_err(|error| trouble(&error))
    }

    fn write_bytes(&mut self, bytes: Vec<u8>) -> io::Result<()> {
        if self.is_in_the_way {
            self.set_aside()?;
        }
        if self.is_written && self.good.as_ref() == Some(&bytes) {
            return Ok(());
        }
        if let Some(good) = self.good.as_ref().filter(|_| !self.is_copied) {
            self.put(good, &self.copy())?;
            self.is_copied = true;
        }
        self.is_written = false;
        self.put(&bytes, &self.file)?;
        self.good = Some(bytes);
        self.is_copied = false;
        if let Some(folder) = self.file.parent() {
            self.disk.sync_folder(folder)?;
        }
        self.is_written = true;
        Ok(())
    }

    /// Puts `bytes` whole into the place of `target`.
    fn put(&self, bytes: &[u8], target: &Path) -> io::Result<()> {
        let new = beside(&self.file, "new");
        // One that a crash left there, or a link that somebody put there.
        match self.disk.remove(&new) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        let done = self.fill(&new, bytes).and_then(|()| self.disk.rename(&new, target));
        if done.is_err() {
            // On a full disk even half a file takes room from others. If it can't go, the next write removes it.
            let _ = self.disk.remove(&new);
        }
        done
    }

    fn fill(&self, new: &Path, bytes: &[u8]) -> io::Result<()> {
        let mut file = match (self.disk.create(new), new.parent()) {
            // Somebody deleted the folder while the app runs.
            (Err(error), Some(folder)) if error.kind() == io::ErrorKind::NotFound => {
                self.disk.create_folder(folder)?;
                self.disk.create(new)?
            }
            (file, _) => file?,
        };
        file.write(bytes)?;
        file.sync()
    }

    /// Moves the damaged file out of the way.
    fn set_aside(&mut self) -> io::Result<PathBuf> {
        let kept = self.free_name(&self.file);
        match self.disk.rename(&self.file, &kept) {
            // Somebody else took it away.
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        self.is_in_the_way = false;
        Ok(kept)
    }

    fn free_name(&self, damaged: &Path) -> PathBuf {
        let time = Moment::now().for_a_name();
        let first = beside(damaged, &format!("damaged-{time}"));
        let others = (2_u32..).map(|number| beside(damaged, &format!("damaged-{time}-{number}")));
        std::iter::once(first).chain(others).find(|name| !self.disk.is_there(name)).unwrap_or_else(|| beside(damaged, "damaged"))
    }

    fn copy(&self) -> PathBuf {
        beside(&self.file, "bak")
    }
}

/// The name of `file` with `.end` behind it.
fn beside(file: &Path, end: &str) -> PathBuf {
    let mut name = file.as_os_str().to_owned();
    name.push(".");
    name.push(end);
    name.into()
}

fn parse<T: Paper>(bytes: &[u8], steps: &[Step]) -> Content<T> {
    // Some editors on Windows put this mark before the text.
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let Ok(Value::Object(mut fields)) = serde_json::from_slice(bytes) else { return Content::Damaged };
    // Every file of ours has a version.
    let Some(version) = fields.remove(VERSION).as_ref().and_then(Value::as_u64) else { return Content::Damaged };
    if version > migrate::newest(steps) {
        return Content::Newer(T::read(fields).map(|(paper, _)| paper));
    }
    match migrate::raise(fields, version, steps).and_then(T::read) {
        Some((paper, strange)) => Content::Good { paper, strange, version },
        None => Content::Damaged,
    }
}

fn render<T: Paper>(paper: &T) -> serde_json::Result<Vec<u8>> {
    let mut value = serde_json::to_value(paper)?;
    if let Value::Object(fields) = &mut value {
        fields.insert(VERSION.to_owned(), migrate::newest(T::STEPS).into());
    }
    let mut bytes = serde_json::to_vec_pretty(&value)?;
    bytes.push(b'\n');
    Ok(bytes)
}

fn trouble(error: &io::Error) -> Trouble {
    match error.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Trouble::DiskFull,
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => Trouble::ReadOnly,
        _ => Trouble::Other(error.to_string()),
    }
}

#[cfg(test)]
#[path = "file_tests.rs"]
mod tests;
