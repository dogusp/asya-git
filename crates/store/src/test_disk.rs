//! A disk in memory that can be cut off at every step, be full, refuse, and show what a loss of power would leave.

use std::{
    collections::{BTreeMap, HashSet},
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use crate::disk::{Disk, Lock, NewFile};

#[derive(Default)]
pub(crate) struct TestDisk(Arc<Mutex<Inner>>);

#[derive(Default, Clone)]
struct Inner {
    /// Contents, and how much of each is safe on the disk.
    contents: Vec<(Vec<u8>, usize)>,
    names: BTreeMap<PathBuf, usize>,
    /// The names that are safe on the disk, and what was done to them since.
    safe_names: BTreeMap<PathBuf, usize>,
    done: Vec<Naming>,
    /// Steps until everything is cut off.
    steps: Option<usize>,
    /// What every step that changes something says.
    refusal: Option<io::ErrorKind>,
    /// Files that are closed to the user.
    unreadable: HashSet<PathBuf>,
    /// A link that leads nowhere.
    loose_link: Option<PathBuf>,
    /// Whether the next write ends in a panic.
    panics: bool,
    /// Bytes that still go onto it.
    room: Option<usize>,
    renamed_to: Vec<PathBuf>,
    locked: HashSet<PathBuf>,
}

#[derive(Clone)]
enum Naming {
    Made(PathBuf, usize),
    Moved(PathBuf, PathBuf),
    Removed(PathBuf),
}

impl Naming {
    fn apply(&self, names: &mut BTreeMap<PathBuf, usize>) {
        match self {
            Self::Made(name, content) => drop(names.insert(name.clone(), *content)),
            Self::Moved(from, to) => {
                if let Some(content) = names.remove(from) {
                    names.insert(to.clone(), content);
                }
            }
            Self::Removed(name) => drop(names.remove(name)),
        }
    }
}

impl Inner {
    fn step(&mut self) -> io::Result<()> {
        if let Some(refusal) = self.refusal {
            return Err(refusal.into());
        }
        match &mut self.steps {
            Some(0) => Err(io::Error::other("cut off")),
            Some(steps) => {
                *steps -= 1;
                Ok(())
            }
            None => Ok(()),
        }
    }

    fn name(&mut self, naming: Naming) {
        naming.apply(&mut self.names);
        self.done.push(naming);
    }
}

impl TestDisk {
    fn inner<R>(&self, work: impl FnOnce(&mut Inner) -> R) -> R {
        work(&mut self.0.lock().unwrap())
    }

    /// Puts a file there, safe on the disk.
    pub(crate) fn put(&self, file: &str, bytes: &[u8]) {
        self.inner(|inner| {
            inner.contents.push((bytes.to_vec(), bytes.len()));
            inner.names.insert(file.into(), inner.contents.len() - 1);
            inner.safe_names = inner.names.clone();
            inner.done.clear();
        });
    }

    pub(crate) fn get(&self, file: &str) -> Option<Vec<u8>> {
        self.inner(|inner| inner.names.get(Path::new(file)).map(|&content| inner.contents[content].0.clone()))
    }

    /// With `/` on every system.
    pub(crate) fn names(&self) -> Vec<String> {
        self.inner(|inner| inner.names.keys().map(|name| name.display().to_string().replace(std::path::MAIN_SEPARATOR, "/")).collect())
    }

    pub(crate) fn holds(&self, bytes: &[u8]) -> bool {
        self.inner(|inner| inner.names.values().any(|&content| inner.contents[content].0 == bytes))
    }

    /// How often a file took this place.
    pub(crate) fn times_replaced(&self, file: &str) -> usize {
        self.inner(|inner| inner.renamed_to.iter().filter(|to| *to == Path::new(file)).count())
    }

    pub(crate) fn cut_after(&self, steps: usize) {
        self.inner(|inner| inner.steps = Some(steps));
    }

    pub(crate) fn refuse(&self, refusal: Option<io::ErrorKind>) {
        self.inner(|inner| inner.refusal = refusal);
    }

    pub(crate) fn make_unreadable(&self, file: &str) {
        self.inner(|inner| inner.unreadable.insert(file.into()));
    }

    pub(crate) fn make_readable(&self) {
        self.inner(|inner| inner.unreadable.clear());
    }

    pub(crate) fn set_loose_link(&self, file: Option<&str>) {
        self.inner(|inner| inner.loose_link = file.map(PathBuf::from));
    }

    pub(crate) fn panic_at_the_next_write(&self) {
        self.inner(|inner| inner.panics = true);
    }

    pub(crate) fn set_room(&self, room: Option<usize>) {
        self.inner(|inner| inner.room = room);
    }

    /// The same disk for a program that starts now: nothing is cut off and nobody holds anything.
    pub(crate) fn as_it_is(&self) -> Self {
        let mut inner = self.inner(|inner| inner.clone());
        inner.steps = None;
        inner.locked.clear();
        Self(Arc::new(Mutex::new(inner)))
    }

    /// All that a loss of power now could leave: any number of the names given since the folder was synced, and of what was not synced
    /// only a part.
    pub(crate) fn after_power_loss(&self) -> Vec<Self> {
        let inner = self.inner(|inner| inner.clone());
        let contents: Vec<_> = inner.contents.iter().map(|(bytes, safe)| (bytes[..*safe].to_vec(), *safe)).collect();
        (0..=inner.done.len())
            .map(|count| {
                let mut names = inner.safe_names.clone();
                inner.done[..count].iter().for_each(|naming| naming.apply(&mut names));
                let left = Inner { contents: contents.clone(), safe_names: names.clone(), names, ..Inner::default() };
                Self(Arc::new(Mutex::new(left)))
            })
            .collect()
    }
}

impl Disk for TestDisk {
    fn real(&self, file: &Path) -> io::Result<PathBuf> {
        if self.inner(|inner| inner.loose_link.as_deref() == Some(file)) {
            return Err(io::ErrorKind::NotFound.into());
        }
        Ok(file.to_owned())
    }

    fn read(&self, file: &Path) -> io::Result<Vec<u8>> {
        self.inner(|inner| {
            if inner.unreadable.contains(file) {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            inner.names.get(file).map(|&content| inner.contents[content].0.clone()).ok_or_else(|| io::ErrorKind::NotFound.into())
        })
    }

    fn is_there(&self, file: &Path) -> bool {
        self.inner(|inner| inner.names.contains_key(file))
    }

    fn create_folder(&self, _folder: &Path) -> io::Result<()> {
        Ok(())
    }

    fn create(&self, file: &Path) -> io::Result<Box<dyn NewFile>> {
        let panics = self.inner(|inner| inner.panics);
        assert!(!panics, "on purpose");
        self.inner(|inner| {
            inner.step()?;
            if inner.names.contains_key(file) {
                return Err(io::ErrorKind::AlreadyExists.into());
            }
            inner.contents.push((Vec::new(), 0));
            let content = inner.contents.len() - 1;
            inner.name(Naming::Made(file.to_owned(), content));
            let opened: Box<dyn NewFile> = Box::new(OpenFile { disk: Arc::clone(&self.0), content });
            Ok(opened)
        })
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.inner(|inner| {
            inner.step()?;
            if !inner.names.contains_key(from) {
                return Err(io::ErrorKind::NotFound.into());
            }
            inner.name(Naming::Moved(from.to_owned(), to.to_owned()));
            inner.renamed_to.push(to.to_owned());
            Ok(())
        })
    }

    fn remove(&self, file: &Path) -> io::Result<()> {
        self.inner(|inner| {
            inner.step()?;
            if !inner.names.contains_key(file) {
                return Err(io::ErrorKind::NotFound.into());
            }
            inner.name(Naming::Removed(file.to_owned()));
            Ok(())
        })
    }

    fn sync_folder(&self, _folder: &Path) -> io::Result<()> {
        self.inner(|inner| {
            inner.step()?;
            inner.safe_names = inner.names.clone();
            inner.done.clear();
            Ok(())
        })
    }

    fn lock(&self, file: &Path) -> io::Result<Option<Lock>> {
        if !self.inner(|inner| inner.locked.insert(file.to_owned())) {
            return Ok(None);
        }
        Ok(Some(Box::new(TestLock { disk: Arc::clone(&self.0), file: file.to_owned() })))
    }
}

struct TestLock {
    disk: Arc<Mutex<Inner>>,
    file: PathBuf,
}

impl Drop for TestLock {
    fn drop(&mut self) {
        self.disk.lock().unwrap().locked.remove(&self.file);
    }
}

struct OpenFile {
    disk: Arc<Mutex<Inner>>,
    content: usize,
}

impl NewFile for OpenFile {
    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        let mut inner = self.disk.lock().unwrap();
        if let Err(cut) = inner.step() {
            // Cut off in the middle.
            inner.contents[self.content].0.extend(&bytes[..bytes.len() / 2]);
            return Err(cut);
        }
        let fits = inner.room.map_or(bytes.len(), |room| room.min(bytes.len()));
        inner.contents[self.content].0.extend(&bytes[..fits]);
        if fits < bytes.len() { Err(io::ErrorKind::StorageFull.into()) } else { Ok(()) }
    }

    fn sync(&mut self) -> io::Result<()> {
        let mut inner = self.disk.lock().unwrap();
        inner.step()?;
        let content = &mut inner.contents[self.content];
        content.1 = content.0.len();
        Ok(())
    }
}
