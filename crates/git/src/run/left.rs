//! Locks that a git of ours left because it was ended hard: on Windows every wish to stop does that, elsewhere the system can. Git itself has no way to remove
//! them then, and each later command would fail at them.
//!
//! The rule is that nobody removes a lock without the user's word, as somebody may be at work. So only those go whose owner is known for certain: with
//! `core.lockfilePid` git writes its number beside each lock, and with `GIT_TRACE2_EVENT` the numbers of all gits of one run are known. Where git is too old
//! for that, or was ended before it had written its number, the lock stays and the user is asked.

use std::{
    collections::HashSet,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    thread::sleep,
    time::Duration,
};

use serde_json::Value;
use tempfile::TempDir;

use super::process::system;

/// Folders of ours below the folder of git start with this.
pub(crate) const SPACE: &str = "asya-for-git-";
/// Lets git write who holds a lock: `index~pid.lock` beside `index.lock`.
pub(super) const TELL_OWNER: &str = "core.lockfilePid=true";
pub(super) const EVENTS: &str = "GIT_TRACE2_EVENT";
const OWNER: &str = "~pid.lock";
/// No number with the word before it is longer.
const OWNER_MAX: u64 = 64;
/// Windows keeps a file of a program that was just ended for a moment.
const TRIES: u32 = 20;
const PAUSE: Duration = Duration::from_millis(25);

/// What is known of one run.
pub(super) struct Run {
    git_dirs: Vec<PathBuf>,
    events: PathBuf,
    /// Gone with this.
    _own: Option<TempDir>,
}

impl Run {
    /// `events` is where somebody else lets git write its events already. None if there is no place for them; the run can do without.
    pub(super) fn new(git_dirs: &[PathBuf], events: Option<PathBuf>) -> Option<Self> {
        let own = match &events {
            Some(_) => None,
            None => Some(tempfile::Builder::new().prefix(SPACE).tempdir_in(git_dirs.first()?).ok()?),
        };
        let events = events.or_else(|| Some(own.as_ref()?.path().join("events")))?;
        Some(Self { git_dirs: git_dirs.to_vec(), events, _own: own })
    }

    pub(super) fn events(&self) -> &Path {
        &self.events
    }

    /// Removes what its gits left. All of them that hold a lock must have ended.
    pub(super) fn tidy_up(&self) {
        let ours = numbers(&fs::read(&self.events).unwrap_or_default());
        if ours.is_empty() {
            return;
        }
        for folder in &self.git_dirs {
            look_through(folder, &ours);
        }
    }
}

/// The numbers of all gits in these events. Each has a name of its own: that of the one that started it, `/`, a time, the computer, and `-P` with its number.
fn numbers(events: &[u8]) -> HashSet<u32> {
    let numbers = events.split(|&byte| byte == b'\n').filter_map(|line| {
        let event = serde_json::from_slice::<Value>(line).ok()?;
        let (_, number) = event["sid"].as_str()?.rsplit('/').next()?.rsplit_once("-P")?;
        u32::from_str_radix(number, 16).ok()
    });
    numbers.collect()
}

fn look_through(folder: &Path, ours: &HashSet<u32>) {
    let Ok(entries) = folder.read_dir() else { return };
    for entry in entries.flatten() {
        // A link leads out of here.
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() {
            if !holds_objects(&entry.path()) {
                look_through(&entry.path(), ours);
            }
        } else if kind.is_file()
            && let Some(name) = entry.file_name().to_str().and_then(|name| name.strip_suffix(OWNER))
        {
            remove(&entry.path().with_file_name(format!("{name}.lock")), &entry.path(), ours);
        }
    }
}

/// Git's store of objects has many folders and no lock in these.
fn holds_objects(folder: &Path) -> bool {
    let is_in_store = folder.parent().and_then(Path::file_name).is_some_and(|parent| parent == "objects");
    is_in_store && folder.file_name().is_some_and(|name| name == "pack" || name.len() == 2)
}

fn remove(lock: &Path, owner: &Path, ours: &HashSet<u32>) {
    let is_ours = || {
        let found = owner.symlink_metadata().ok().filter(|found| found.len() <= OWNER_MAX)?;
        let number = fs::read_to_string(owner).ok()?.strip_prefix("pid ")?.trim_end().parse().ok()?;
        (ours.contains(&number) && !system::runs(number)).then_some(found)
    };
    let Some(written) = is_ours() else { return };
    // Git takes the lock and then writes its number. A lock that is newer was taken by somebody else after ours had let it go.
    let is_newer = lock.symlink_metadata().is_ok_and(|lock| match (lock.created(), written.modified()) {
        (Ok(taken), Ok(written)) => taken > written,
        _ => true,
    });
    if is_newer || gone(lock) {
        gone(owner);
    }
}

fn gone(file: &Path) -> bool {
    for _ in 0..TRIES {
        match fs::remove_file(file) {
            Err(error) if error.kind() == ErrorKind::PermissionDenied => sleep(PAUSE),
            Err(error) => return error.kind() == ErrorKind::NotFound,
            Ok(()) => return true,
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    /// No program has it: it is over the most that Linux and macOS give, and no multiple of four as on Windows.
    const DEAD: u32 = 0x7fff_fff1;

    fn events(numbers: &[u32]) -> String {
        let line = |number| {
            format!("{{\"event\":\"start\",\"sid\":\"20270101T000000.000000Z-H0a-P00000001/20270101T000000.000000Z-Hab-P{number:08x}\"}}\n")
        };
        numbers.iter().map(line).collect()
    }

    /// A folder of git with one lock, and what its owner is said to be.
    fn left(owner: &str, ours: &[u32]) -> (tempfile::TempDir, [bool; 2]) {
        let folder = tempfile::tempdir().unwrap();
        let git_dir = folder.path().join("git");
        fs::create_dir_all(git_dir.join("refs/heads")).unwrap();
        let (lock, number) = (git_dir.join("refs/heads/a.lock"), git_dir.join("refs/heads/a~pid.lock"));
        fs::write(&lock, "").unwrap();
        fs::write(&number, owner).unwrap();
        let log = folder.path().join("events");
        fs::write(&log, events(ours)).unwrap();
        Run::new(&[git_dir], Some(log)).unwrap().tidy_up();
        (folder, [lock.exists(), number.exists()])
    }

    #[test]
    fn a_lock_of_ours_goes() {
        assert_eq!(left(&format!("pid {DEAD}\n"), &[7, DEAD]).1, [false, false]);
    }

    #[test]
    fn a_lock_of_somebody_else_stays() {
        for (owner, ours) in [(format!("pid {DEAD}\n"), vec![DEAD - 2]), (String::new(), vec![DEAD]), (format!("{DEAD}"), vec![DEAD])] {
            assert_eq!(left(&owner, &ours).1, [true, true], "{owner}");
        }
    }

    /// Git can leave one of its own at work in the background.
    #[cfg(unix)]
    #[test]
    fn a_lock_of_ours_that_is_still_held_stays() {
        let own = std::process::id();
        assert_eq!(left(&format!("pid {own}\n"), &[own]).1, [true, true]);
    }

    #[test]
    fn a_lock_that_was_taken_after_ours_stays() {
        let folder = tempfile::tempdir().unwrap();
        let (lock, number, log) = (folder.path().join("index.lock"), folder.path().join("index~pid.lock"), folder.path().join("events"));
        fs::write(&number, format!("pid {DEAD}\n")).unwrap();
        fs::write(&log, events(&[DEAD])).unwrap();
        sleep(Duration::from_millis(50));
        fs::write(&lock, "").unwrap();
        Run::new(&[folder.path().to_path_buf()], Some(log)).unwrap().tidy_up();
        assert_eq!([lock.exists(), number.exists()], [true, false]);
    }

    #[test]
    fn what_is_no_event_says_nothing() {
        let text = format!("\n{{\n{{\"sid\":5}}\n{{\"sid\":\"a-Pzz\"}}\n{{\"sid\":\"a\"}}\n{}", events(&[255]));
        assert_eq!(numbers(text.as_bytes()), HashSet::from([255]));
    }
}
