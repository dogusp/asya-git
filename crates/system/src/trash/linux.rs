//! The freedesktop trash (<https://specifications.freedesktop.org/trash-spec/latest/>), written here because no program that does it is
//! on every desktop. A file goes to a trash of its own disk, so that it is moved and never copied: a copy that breaks off would leave two halves.
//!
//! In Flatpak the portal does it, as the sandbox sees neither the user's trash nor the top of a disk.

use std::{
    ffi::{OsStr, OsString},
    fs::{self, DirBuilder, File, OpenOptions},
    io::{self, Write as _},
    os::{
        fd::OwnedFd,
        unix::{
            ffi::{OsStrExt as _, OsStringExt as _},
            fs::{DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _},
        },
    },
    path::{Path, PathBuf},
};

use rustix::fs::{AtFlags, CWD, Mode, OFlags, RenameFlags, StatxFlags, renameat_with, statx};

use super::{Done, Why, blocking, why};
use crate::linux::{escaped, is_flatpak, portal};

/// The longest name of a file, in bytes.
const NAME_MAX: usize = 255;
const NOTE_ENDING: &str = ".trashinfo";
/// How many names are tried for one item.
const TRIES: u32 = 10_000;

pub(super) async fn take(path: &Path) -> Result<Done, Why> {
    if is_flatpak() {
        // Without the limit that other calls have: a folder of another disk may take long, and what is given up here would still go.
        let bus = zbus::Connection::session().await.map_err(|error| refusal(&error))?;
        return through_the_portal(&bus, path).await.map(|()| Done::InTrash(None));
    }
    let path = path.to_owned();
    blocking(move || {
        let path = whole(&path)?;
        let user = rustix::process::getuid().as_raw();
        let own = data_home().map(|data| data.join("Trash"));
        let trash = Trash::of(&path, own.as_deref(), user)?;
        trash.take(&path).map(|now| Done::InTrash(Some(now)))
    })
    .await
}

async fn through_the_portal(bus: &zbus::Connection, path: &Path) -> Result<(), Why> {
    let own = path.to_owned();
    let item = blocking(move || opened(&own)).await?;
    let part = portal::part(bus, "org.freedesktop.portal.Trash").await.map_err(|error| refusal(&error))?;
    let answer: zbus::Result<u32> = part.call("TrashFile", &(zbus::Fd::from(&item),)).await;
    let failed = match answer {
        Ok(1) => return Ok(()),
        Ok(_) => Why::Refused,
        Err(error) => refusal(&error),
    };
    // It may have gone all the same, when the portal ended before it could say so.
    let own = path.to_owned();
    blocking(move || own.symlink_metadata().map(drop).map_err(|error| why(&error))).await?;
    Err(failed)
}

/// The item, open in the way by which the portal knows which one is meant. It wants one that may be written, and what stands only for the place
/// (`O_PATH`) it takes for folders, but not together with `O_NOFOLLOW`. So a link is looked for before, and that it is the same is looked at
/// afterwards.
fn opened(path: &Path) -> Result<OwnedFd, Why> {
    let found = path.symlink_metadata().map_err(|error| why(&error))?;
    if found.is_symlink() {
        return Err(Why::Link);
    }
    let for_writing = OFlags::RDWR | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let written = if found.is_file() { rustix::fs::open(path, for_writing, Mode::empty()).ok() } else { None };
    let item = match written {
        Some(item) => File::from(item),
        None => File::from(rustix::fs::open(path, OFlags::PATH | OFlags::CLOEXEC, Mode::empty()).map_err(|error| why(&error.into()))?),
    };
    let now = item.metadata().map_err(|error| why(&error))?;
    if (now.dev(), now.ino()) != (found.dev(), found.ino()) {
        return Err(Why::Other("it was changed in this moment".to_owned()));
    }
    Ok(item.into())
}

fn refusal(error: &zbus::Error) -> Why {
    if crate::linux::is_absent(error) { Why::NoTrash } else { Why::Other(error.to_string()) }
}

fn data_home() -> Option<PathBuf> {
    let variable = |name| std::env::var_os(name).map(PathBuf::from).filter(|path| path.is_absolute());
    variable("XDG_DATA_HOME").or_else(|| Some(variable("HOME")?.join(".local/share")))
}

/// `path` with no link on the way to it. What stands at its end may be one, and stays one.
fn whole(path: &Path) -> Result<PathBuf, Why> {
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(Why::Other("this has no name".to_owned()));
    };
    Ok(folder.canonicalize().map_err(|error| why(&error))?.join(name))
}

/// Where a file can be moved to without being copied: the same disk, by the same way to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Place {
    disk: (u32, u32),
    /// `None` on a kernel before 5.8.
    mount: Option<u64>,
}

impl Place {
    fn of(folder: &Path) -> io::Result<Self> {
        let found = statx(CWD, folder, AtFlags::SYMLINK_NOFOLLOW, StatxFlags::BASIC_STATS | StatxFlags::MNT_ID)?;
        let has_mount = found.stx_mask & StatxFlags::MNT_ID.bits() != 0;
        Ok(Self { disk: (found.stx_dev_major, found.stx_dev_minor), mount: has_mount.then_some(found.stx_mnt_id) })
    }
}

struct Trash {
    folder: PathBuf,
    /// The top of the disk, from where its trash writes the paths; `None`: whole paths.
    top: Option<PathBuf>,
}

impl Trash {
    /// The trash for what is at `path`: the user's own at `own`, or that of the disk.
    fn of(path: &Path, own: Option<&Path>, user: u32) -> Result<Self, Why> {
        let folder = path.parent().unwrap_or(path);
        let place = Place::of(folder).map_err(|error| why(&error))?;
        if let Some(own) = own {
            match private(own, true).and_then(|()| Place::of(&own.canonicalize()?)) {
                Ok(of_own) if of_own == place => return Ok(Self { folder: own.to_owned(), top: None }),
                Ok(_) => {}
                // A full disk, for example; the one the file is on may have room.
                Err(error) => tracing::info!(%error, "the home trash can't be used"),
            }
        }
        let is_same = |folder: &&Path| Place::of(folder).is_ok_and(|other| other == place);
        let top = folder.ancestors().take_while(is_same).last().unwrap_or(folder);
        let trash = of_disk(top, user).ok_or(Why::NoTrash)?;
        Ok(Self { folder: trash, top: Some(top.to_owned()) })
    }

    /// Moves `path` here; where it is then.
    ///
    /// The note is written first: a note without a file is harmless, and a file without a note could not be put back.
    fn take(&self, path: &Path) -> Result<PathBuf, Why> {
        let (files, notes) = (self.folder.join("files"), self.folder.join("info"));
        for folder in [&files, &notes] {
            private(folder, false).map_err(|error| why(&error))?;
        }
        let from = match &self.top {
            Some(top) => path.strip_prefix(top).map_err(|_| Why::NoTrash)?,
            None => path,
        };
        let note = format!("[Trash Info]\nPath={}\nDeletionDate={}\n", escaped(from), now());
        let name = path.file_name().ok_or(Why::Gone)?;
        for number in 1..=TRIES {
            let name = numbered(name, number);
            let mut note_name = name.clone();
            note_name.push(NOTE_ENDING);
            let note_path = notes.join(note_name);
            // Whoever makes the note has the name.
            let mut file = match OpenOptions::new().write(true).create_new(true).mode(0o600).open(&note_path) {
                Ok(file) => file,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(why(&error)),
            };
            let target = files.join(&name);
            let moved = file.write_all(note.as_bytes()).and_then(|()| file.sync_all()).and_then(|()| rename(path, &target));
            let Err(error) = moved else { return Ok(target) };
            if let Err(error) = fs::remove_file(&note_path) {
                tracing::debug!(%error, "a note in the trash has no file");
            }
            // A file without a note is there, left over from somebody else.
            if error.kind() != io::ErrorKind::AlreadyExists {
                return Err(why(&error));
            }
        }
        Err(Why::Other("the trash has too many of this name".to_owned()))
    }
}

/// Moves without ever replacing something.
fn rename(from: &Path, to: &Path) -> io::Result<()> {
    match renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
        // Some disks, network ones above all, don't know the flag. The name is ours by its note, so nobody puts something there meanwhile.
        Err(rustix::io::Errno::INVAL | rustix::io::Errno::NOSYS) => {
            if to.symlink_metadata().is_ok() {
                return Err(io::ErrorKind::AlreadyExists.into());
            }
            fs::rename(from, to)
        }
        done => done.map_err(Into::into),
    }
}

/// The user's trash at the top of a disk, if there may be one.
fn of_disk(top: &Path, user: u32) -> Option<PathBuf> {
    // One for all, made by whoever looks after the computer. It counts only if nobody can take away another's folder, and is no link.
    let shared = top.join(".Trash");
    if shared.symlink_metadata().is_ok_and(|found| found.is_dir() && found.mode() & 0o1000 != 0) {
        let own = shared.join(user.to_string());
        if is_usable(&own, user) {
            return Some(own);
        }
    }
    let own = top.join(format!(".Trash-{user}"));
    is_usable(&own, user).then_some(own)
}

/// Makes the folder if needed. It has to be the user's alone, as others can write at the top of many disks.
fn is_usable(folder: &Path, user: u32) -> bool {
    let made = private(folder, false).and_then(|()| folder.symlink_metadata());
    match made {
        Ok(found) => found.is_dir() && found.uid() == user && found.mode() & 0o022 == 0,
        Err(error) => {
            tracing::debug!(%error, "a disk has no trash");
            false
        }
    }
}

/// Makes `folder` for the user alone, if it is not there.
fn private(folder: &Path, with_parents: bool) -> io::Result<()> {
    match DirBuilder::new().recursive(with_parents).mode(0o700).create(folder) {
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        done => done,
    }
}

/// `name`, and from the second on `name.2` with its ending kept: `a.2.txt`. Short enough for its note.
fn numbered(name: &OsStr, number: u32) -> OsString {
    let bytes = name.as_bytes();
    let (stem, ending) = match bytes.iter().rposition(|&byte| byte == b'.') {
        // A name that begins with the dot has no ending, and a long one is none.
        Some(at) if at > 0 && bytes.len() - at <= 20 => bytes.split_at(at),
        _ => (bytes, &[][..]),
    };
    let number = if number == 1 { String::new() } else { format!(".{number}") };
    let room = NAME_MAX - NOTE_ENDING.len() - number.len() - ending.len();
    let mut stem = &stem[..stem.len().min(room)];
    // Not in the middle of a letter, if it is text.
    if let Err(error) = std::str::from_utf8(stem)
        && error.error_len().is_none()
    {
        stem = &stem[..error.valid_up_to()];
    }
    OsString::from_vec([stem, number.as_bytes(), ending].concat())
}

fn now() -> String {
    jiff::ZonedDateTime::now().strftime("%Y-%m-%dT%H:%M:%S").to_string()
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{PermissionsExt as _, symlink};

    use super::*;

    /// A folder that stands for the top of a disk, never the user's.
    struct Disk(tempfile::TempDir);

    impl Disk {
        fn new() -> Self {
            Self(tempfile::tempdir().unwrap())
        }

        fn at(&self, name: &str) -> PathBuf {
            self.0.path().canonicalize().unwrap().join(name)
        }

        fn file(&self, name: &str, content: &str) -> PathBuf {
            let path = self.at(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, content).unwrap();
            path
        }

        fn trash(&self, is_own: bool) -> Trash {
            let folder = self.at("T");
            private(&folder, false).unwrap();
            Trash { folder, top: (!is_own).then(|| self.at("")) }
        }
    }

    fn user() -> u32 {
        rustix::process::getuid().as_raw()
    }

    #[test]
    fn a_file_goes_with_a_note_that_leads_back() {
        let disk = Disk::new();
        let path = disk.file("in/a b%.txt", "content");
        let now = disk.trash(true).take(&path).unwrap();
        assert!(!path.exists());
        assert_eq!(now, disk.at("T/files/a b%.txt"));
        assert_eq!(fs::read_to_string(&now).unwrap(), "content");
        let note = fs::read_to_string(disk.at("T/info/a b%.txt.trashinfo")).unwrap();
        let lines: Vec<_> = note.lines().collect();
        assert_eq!(lines[0], "[Trash Info]");
        assert_eq!(lines[1], format!("Path={}", escaped(&path)));
        assert!(lines[1].ends_with("in/a%20b%25.txt"));
        let date = lines[2].strip_prefix("DeletionDate=").unwrap();
        assert!(date.len() == 19 && date.as_bytes()[10] == b'T', "{date}");
    }

    #[test]
    fn the_trash_of_a_disk_writes_paths_from_its_top() {
        let disk = Disk::new();
        let path = disk.file("in/a", "");
        disk.trash(false).take(&path).unwrap();
        assert!(fs::read_to_string(disk.at("T/info/a.trashinfo")).unwrap().contains("\nPath=in/a\n"));
    }

    #[test]
    fn nothing_in_the_trash_is_ever_replaced() {
        let disk = Disk::new();
        // One that somebody left there without a note.
        disk.file("T/files/a.2.txt", "stray");
        for content in ["one", "two", "three"] {
            disk.trash(true).take(&disk.file("a.txt", content)).unwrap();
        }
        let content = |name: &str| fs::read_to_string(disk.at("T/files").join(name)).unwrap();
        assert_eq!([content("a.txt"), content("a.2.txt"), content("a.3.txt"), content("a.4.txt")], ["one", "stray", "two", "three"]);
        assert!(!disk.at("T/info/a.2.txt.trashinfo").exists());
    }

    #[test]
    fn a_folder_goes_whole_and_a_link_goes_itself() {
        let disk = Disk::new();
        let kept = disk.file("kept", "x");
        disk.file("d/inner/file", "y");
        symlink(&kept, disk.at("link")).unwrap();
        symlink("/not/there", disk.at("broken")).unwrap();
        for name in ["d", "link", "broken"] {
            disk.trash(true).take(&disk.at(name)).unwrap();
            assert!(disk.at(name).symlink_metadata().is_err());
        }
        assert_eq!(fs::read_to_string(disk.at("T/files/d/inner/file")).unwrap(), "y");
        assert_eq!(fs::read_link(disk.at("T/files/link")).unwrap(), kept);
        assert_eq!(fs::read_to_string(kept).unwrap(), "x");
    }

    #[test]
    fn what_fails_stays_and_leaves_no_note() {
        let disk = Disk::new();
        let trash = disk.trash(true);
        assert_eq!(trash.take(&disk.at("gone")), Err(Why::Gone));
        // A folder can't go into itself.
        assert!(trash.take(&disk.at("T")).is_err());
        assert!(disk.at("T/files").is_dir());
        assert_eq!(fs::read_dir(disk.at("T/info")).unwrap().count(), 0);
    }

    #[test]
    fn the_own_trash_is_taken_on_the_same_disk() {
        let disk = Disk::new();
        let path = disk.file("a", "");
        let own = disk.at("data/Trash");
        let trash = Trash::of(&path, Some(&own), user()).unwrap();
        assert_eq!((trash.folder, trash.top), (own.clone(), None));
        assert_eq!(fs::metadata(own).unwrap().permissions().mode() & 0o777, 0o700);
    }

    #[test]
    fn a_disk_has_one_trash_for_each_user() {
        let disk = Disk::new();
        let expected = disk.at(&format!(".Trash-{}", user()));
        assert_eq!(of_disk(&disk.at(""), user()), Some(expected.clone()));
        assert_eq!(fs::metadata(expected).unwrap().permissions().mode() & 0o777, 0o700);
        // The shared one comes first, but only with its sticky bit.
        fs::create_dir(disk.at(".Trash")).unwrap();
        assert!(of_disk(&disk.at(""), user()).unwrap().ends_with(format!(".Trash-{}", user())));
        fs::set_permissions(disk.at(".Trash"), fs::Permissions::from_mode(0o1777)).unwrap();
        assert_eq!(of_disk(&disk.at(""), user()), Some(disk.at(&format!(".Trash/{}", user()))));
    }

    #[test]
    fn a_trash_that_others_could_have_prepared_is_not_used() {
        let disk = Disk::new();
        let elsewhere = disk.at("elsewhere");
        fs::create_dir(&elsewhere).unwrap();
        let own = disk.at(&format!(".Trash-{}", user()));
        symlink(&elsewhere, &own).unwrap();
        assert_eq!(of_disk(&disk.at(""), user()), None);
        fs::remove_file(&own).unwrap();
        fs::create_dir(&own).unwrap();
        fs::set_permissions(&own, fs::Permissions::from_mode(0o777)).unwrap();
        assert_eq!(of_disk(&disk.at(""), user()), None);
        // In order now, but another's.
        fs::set_permissions(&own, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(is_usable(&own, user()) && !is_usable(&own, user() + 1));
    }

    #[test]
    fn names_stay_short_enough_and_keep_their_ending() {
        let numbered = |name: &str, number| numbered(OsStr::new(name), number).into_string().unwrap();
        assert_eq!(numbered("a.tar.gz", 1), "a.tar.gz");
        assert_eq!(numbered("a.tar.gz", 2), "a.tar.2.gz");
        assert_eq!(numbered(".gitignore", 3), ".gitignore.3");
        assert_eq!(numbered("a", 2), "a.2");
        for name in ["ü".repeat(127), format!("{}.txt", "x".repeat(251)), format!("x{}", "ü".repeat(127))] {
            for number in [1, TRIES] {
                assert!(numbered(&name, number).len() + NOTE_ENDING.len() <= NAME_MAX);
            }
        }
    }

    #[tokio::test]
    async fn the_portal_gets_the_item_itself_and_its_answer_counts() {
        use crate::linux::test_bus::{FakePortal, TestBus};
        let disk = Disk::new();
        let path = disk.file("a b", "");
        let bus = TestBus::start().await;
        let us = bus.connect().await;
        assert_eq!(through_the_portal(&us, &path).await, Err(Why::NoTrash));
        let portal = FakePortal::on(&bus).await;
        assert_eq!(through_the_portal(&us, &path).await, Ok(()));
        portal.answer(0);
        assert_eq!(through_the_portal(&us, &path).await, Err(Why::Refused));
        assert_eq!(portal.calls()[0].what, path.to_str().unwrap());
        assert_eq!(through_the_portal(&us, &disk.at("gone")).await, Err(Why::Gone));
        assert!(portal.calls().is_empty());
    }

    /// The stand-in refuses what the real one does.
    #[tokio::test]
    async fn the_portal_takes_folders_and_files_and_never_what_a_link_leads_to() {
        use crate::linux::test_bus::{FakePortal, TestBus};
        let disk = Disk::new();
        let file = disk.file("folder/a", "");
        symlink("a", disk.at("folder/link")).unwrap();
        symlink("none", disk.at("folder/broken")).unwrap();
        let bus = TestBus::start().await;
        let us = bus.connect().await;
        let portal = FakePortal::on(&bus).await;
        for path in [&file, &disk.at("folder")] {
            assert_eq!(through_the_portal(&us, path).await, Ok(()));
            assert_eq!(portal.calls()[0].what, path.to_str().unwrap());
        }
        for link in ["folder/link", "folder/broken"] {
            assert_eq!(through_the_portal(&us, &disk.at(link)).await, Err(Why::Link));
        }
        assert!(portal.calls().is_empty());
    }

    #[test]
    fn a_file_that_may_not_be_written_is_only_pointed_at() {
        let disk = Disk::new();
        let file = disk.file("a", "x");
        assert!(!rustix::fs::fcntl_getfl(opened(&file).unwrap()).unwrap().contains(OFlags::PATH));
        fs::set_permissions(&file, fs::Permissions::from_mode(0o444)).unwrap();
        let flags = rustix::fs::fcntl_getfl(opened(&file).unwrap()).unwrap();
        // The administrator may write everything.
        assert!(flags.contains(OFlags::PATH) || user() == 0);
        assert!(!(flags.contains(OFlags::PATH) && flags.contains(OFlags::NOFOLLOW)));
        assert_eq!(fs::read_to_string(&file).unwrap(), "x");
    }

    #[test]
    fn a_link_on_the_way_is_resolved_and_the_last_one_is_not() {
        let disk = Disk::new();
        disk.file("real/x", "");
        symlink(disk.at("real"), disk.at("way")).unwrap();
        symlink("x", disk.at("real/last")).unwrap();
        assert_eq!(whole(&disk.at("way/last")).unwrap(), disk.at("real/last"));
        assert_eq!(whole(&disk.at("none/last")), Err(Why::Gone));
    }
}
