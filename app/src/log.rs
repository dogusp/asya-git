//! The log: one file that never grows beyond a limit, with the one before it beside. "Show logs" in the menu opens its folder.
//!
//! What stands in it can be sent to us by the user, so it has no names, paths or addresses, unless the user switched on the detailed log to
//! find an error with. Tokens are in neither (docs/ARCHITECTURE.md §7).

use std::{
    fs::{File, OpenOptions},
    io::{self, IsTerminal as _, Write},
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use tracing::Level;
use tracing_subscriber::{filter::dynamic_filter_fn, layer::SubscriberExt as _, util::SubscriberInitExt as _};

/// How large one file gets, in bytes.
const LIMIT: u64 = 2 * 1024 * 1024;

static IS_DETAILED: AtomicBool = AtomicBool::new(false);

/// Whether paths, branches and addresses are written as well.
pub(crate) fn set_detailed(is_detailed: bool) {
    IS_DETAILED.store(is_detailed, Ordering::Relaxed);
}

/// Everything of ours from `INFO`, or `DEBUG` in the detailed log; of the libraries, whose words are not ours to
/// vouch for, warnings in the detailed log alone.
fn is_wanted(target: &str, level: Level, is_detailed: bool) -> bool {
    match (target.starts_with("asya_for_git"), is_detailed) {
        (true, true) => level <= Level::DEBUG,
        (true, false) => level <= Level::INFO,
        (false, true) => level <= Level::WARN,
        (false, false) => false,
    }
}

/// Writes to a file in `folder` from now on, and to the terminal if there is one.
///
/// # Errors
///
/// If the file can't be written. The terminal is used even then.
pub(crate) fn start(folder: Option<&Path>) -> io::Result<()> {
    let (file, trouble) = match folder.map(|folder| LogFile::open(folder.join("asya-for-git.log"), LIMIT)) {
        Some(Ok(file)) => (Some(file), None),
        Some(Err(error)) => (None, Some(error)),
        None => (None, None),
    };
    let file = file.map(|file| tracing_subscriber::fmt::layer().with_ansi(false).log_internal_errors(false).with_writer(Mutex::new(file)));
    let terminal = io::stderr()
        .is_terminal()
        .then(|| tracing_subscriber::fmt::layer().with_ansi(false).log_internal_errors(false).with_writer(io::stderr));
    let filter = dynamic_filter_fn(|about, _| is_wanted(about.target(), *about.level(), IS_DETAILED.load(Ordering::Relaxed)));
    // One that is there already stays: a test may have set it.
    let _ = tracing_subscriber::registry().with(filter).with(file).with(terminal).try_init();
    std::panic::set_hook(Box::new(|panic| {
        // Not its words: they can hold what it was working on.
        let place = panic.location().map(ToString::to_string).unwrap_or_default();
        tracing::error!(place, "a part of the app failed");
        tracing::debug!(%panic, "its words");
    }));
    trouble.map_or(Ok(()), Err)
}

/// A file that begins anew when it is full.
struct LogFile {
    path: PathBuf,
    file: File,
    size: u64,
    limit: u64,
}

impl LogFile {
    fn open(path: PathBuf, limit: u64) -> io::Result<Self> {
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        let size = file.metadata()?.len();
        Ok(Self { path, file, size, limit })
    }

    fn begin_anew(&mut self) -> io::Result<()> {
        std::fs::rename(&self.path, self.path.with_extension("old.log"))?;
        *self = Self::open(self.path.clone(), self.limit)?;
        Ok(())
    }
}

impl Write for LogFile {
    // The subscriber hands over whole lines.
    fn write(&mut self, line: &[u8]) -> io::Result<usize> {
        if self.size > 0 && self.size.saturating_add(line.len() as u64) > self.limit && self.begin_anew().is_err() {
            // On Windows another program may hold the old one: tried again after as much again.
            self.size = 0;
        }
        let written = self.file.write(line)?;
        self.size += written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_never_grows_beyond_its_limit() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.log");
        let mut file = LogFile::open(path.clone(), 100).unwrap();
        for number in 0..50 {
            writeln!(file, "line {number:03}").unwrap();
            assert!(std::fs::metadata(&path).unwrap().len() <= 100);
        }
        let old = std::fs::read_to_string(folder.path().join("a.old.log")).unwrap();
        let new = std::fs::read_to_string(&path).unwrap();
        assert!(new.ends_with("line 049\n"));
        // Nothing between the two is missing.
        let numbers: Vec<_> = old.lines().chain(new.lines()).map(|line| line[5..].parse::<u32>().unwrap()).collect();
        assert!(numbers.windows(2).all(|two| two[0] + 1 == two[1]), "{numbers:?}");
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 2);
    }

    #[test]
    fn an_old_file_goes_on() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.log");
        std::fs::write(&path, "x".repeat(95)).unwrap();
        let mut file = LogFile::open(path.clone(), 100).unwrap();
        file.write_all(b"0123456789").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "0123456789");
    }

    #[test]
    fn names_are_only_in_the_detailed_log() {
        assert!(is_wanted("asya_for_git_git::run", Level::INFO, false));
        assert!(!is_wanted("asya_for_git_git::run", Level::DEBUG, false));
        assert!(is_wanted("asya_for_git", Level::DEBUG, true));
        assert!(!is_wanted("asya_for_git", Level::TRACE, true));
        // A library's own words can hold a header or an address.
        assert!(!is_wanted("reqwest::connect", Level::INFO, true) && is_wanted("zbus", Level::WARN, true));
        assert!(!is_wanted("reqwest::connect", Level::ERROR, false));
    }
}
