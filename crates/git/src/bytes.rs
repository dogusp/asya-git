//! From the bytes git writes to the types of this app, and back.

use std::{
    ffi::OsStr,
    fmt::Write as _,
    fs::{File, Metadata},
    io::{self, Read as _},
    path::{Path, PathBuf},
    str::FromStr,
    time::{Duration, SystemTime},
};

use asya_for_git_model::{Failure, FailureKind, ObjectId, RepoPath};
use sha2::{Digest as _, Sha256};

/// What git wrote is not in the form its documentation promises: where that was noticed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the answer of git can't be read: {0}")]
pub(crate) struct Malformed(pub(crate) &'static str);

impl From<Malformed> for Failure {
    fn from(malformed: Malformed) -> Self {
        Self::with_details(FailureKind::Unknown, malformed.to_string())
    }
}

/// A folder or file of this computer.
#[cfg(unix)]
#[allow(clippy::unnecessary_wraps, reason = "it can fail on Windows")]
pub(crate) fn path(bytes: &[u8]) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    Some(PathBuf::from(OsStr::from_bytes(bytes)))
}

/// A folder or file of this computer. Git for Windows writes them in UTF-8, and whole ones with `/`, where people and other programs have `\`. A part of
/// one stays as it is: it can be what Git is asked for.
#[cfg(not(unix))]
pub(crate) fn path(bytes: &[u8]) -> Option<PathBuf> {
    let text = std::str::from_utf8(bytes).ok()?;
    let path = Path::new(text);
    Some(if path.is_absolute() { PathBuf::from(text.replace('/', "\\")) } else { path.to_path_buf() })
}

/// The bytes of an argument, for what git reads from its input. On Windows names are checked to be Unicode before, so that this is UTF-8.
pub(crate) fn of(text: &OsStr) -> &[u8] {
    text.as_encoded_bytes()
}

pub(crate) fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

pub(crate) fn number<T: FromStr>(bytes: &[u8]) -> Option<T> {
    std::str::from_utf8(bytes).ok()?.parse().ok()
}

/// A full id. The one of nothing is none.
pub(crate) fn id(bytes: &[u8]) -> Option<ObjectId> {
    ObjectId::parse(std::str::from_utf8(bytes).ok()?).ok().filter(|id| !id.is_zero())
}

/// The mode of a file, `100644`. The one of nothing is none.
pub(crate) fn mode(bytes: &[u8]) -> Option<u32> {
    u32::from_str_radix(std::str::from_utf8(bytes).ok()?, 8).ok().filter(|&mode| mode != 0)
}

/// The mode Git would give a file or link that it has not been asked about.
#[cfg(unix)]
pub(crate) fn mode_on_disk(found: &Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    match found {
        found if found.is_symlink() => 0o120_000,
        found if found.permissions().mode() & 0o100 != 0 => 0o100_755,
        _ => 0o100_644,
    }
}

/// The mode Git would give a file or link that it has not been asked about. Windows has no mark for programs.
#[cfg(not(unix))]
pub(crate) fn mode_on_disk(found: &Metadata) -> u32 {
    if found.is_symlink() { 0o120_000 } else { 0o100_644 }
}

/// Where a path really leads, with every link on it followed. One that leads nowhere stays as it is. On Windows it has the usual form, as git and the user
/// write it.
pub(crate) fn real(path: &Path) -> PathBuf {
    dunce::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// The SHA-256 of a file as it stands on the disk.
pub(crate) fn hash_of_file(file: &Path) -> io::Result<String> {
    let mut file = File::open(file)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        match file.read(&mut buffer) {
            Ok(0) => return Ok(hex(&hasher.finalize())),
            Ok(read) => hasher.update(&buffer[..read]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut out, byte| {
        // Writing into a string can't fail.
        let _ = write!(out, "{byte:02x}");
        out
    })
}

/// Without the one line break git ends an answer with. A name may end with another.
pub(crate) fn one_answer(bytes: &[u8]) -> &[u8] {
    bytes.strip_suffix(b"\n").unwrap_or(bytes)
}

pub(crate) fn split_once(bytes: &[u8], at: u8) -> Option<(&[u8], &[u8])> {
    let place = bytes.iter().position(|&byte| byte == at)?;
    Some((&bytes[..place], &bytes[place + 1..]))
}

/// Records of `count` fields that each end with a NUL, the records with or without a line break between them.
pub(crate) fn records(bytes: &[u8], count: usize) -> Result<Vec<Vec<&[u8]>>, Malformed> {
    let bytes = bytes.strip_suffix(b"\n").unwrap_or(bytes);
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    let bytes = bytes.strip_suffix(b"\0").ok_or(Malformed("a record was cut off"))?;
    let fields: Vec<_> = bytes.split(|&byte| byte == 0).collect();
    if count == 0 || !fields.len().is_multiple_of(count) {
        return Err(Malformed("a record has another number of fields"));
    }
    Ok(fields
        .chunks(count)
        .map(|record| {
            let mut record = record.to_vec();
            record[0] = record[0].strip_prefix(b"\n").unwrap_or(record[0]);
            record
        })
        .collect())
}

/// `1700000000 +0200` as a moment and minutes east of Greenwich. A commit can carry any nonsense there; that counts as 1970.
pub(crate) fn moment(bytes: &[u8]) -> (SystemTime, i16) {
    let (seconds, zone) = split_once(bytes, b' ').unwrap_or((bytes, b""));
    let seconds = number::<i64>(seconds).unwrap_or(0);
    let distance = Duration::from_secs(seconds.unsigned_abs());
    let time = if seconds < 0 { SystemTime::UNIX_EPOCH.checked_sub(distance) } else { SystemTime::UNIX_EPOCH.checked_add(distance) };
    (time.unwrap_or(SystemTime::UNIX_EPOCH), offset(zone).unwrap_or(0))
}

fn offset(zone: &[u8]) -> Option<i16> {
    let [sign @ (b'+' | b'-'), digits @ ..] = zone else { return None };
    if digits.len() != 4 || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let minutes = number::<i16>(&digits[..2])? * 60 + number::<i16>(&digits[2..])?;
    Some(if *sign == b'-' { -minutes } else { minutes })
}

/// Where a file of a repository lies on this computer. None if this system can't have such a name, or if a folder on the way is a link:
/// Git never follows one there, as it could lead out of the repository.
pub(crate) fn in_folder(root: &Path, path: &RepoPath) -> Option<PathBuf> {
    // A drive or a stream of Windows would lead elsewhere.
    if cfg!(windows) && path.as_bytes().iter().any(|byte| b":\\".contains(byte)) {
        return None;
    }
    let mut place = root.to_path_buf();
    let mut parts = path.as_bytes().split(|&byte| byte == b'/').peekable();
    while let Some(part) = parts.next() {
        place.push(self::path(part)?);
        if parts.peek().is_some() && place.symlink_metadata().is_ok_and(|found| found.file_type().is_symlink()) {
            return None;
        }
    }
    Some(place)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn records_with_and_without_line_breaks() {
        assert_eq!(records(b"", 2).unwrap(), Vec::<Vec<&[u8]>>::new());
        assert_eq!(records(b"a\0b\0\nc\0\nd\0\n", 2).unwrap(), [[&b"a"[..], b"b"], [&b"c"[..], b"\nd"]]);
        assert_eq!(records(b"a\0b\0c\0d\0", 2).unwrap(), [[&b"a"[..], b"b"], [&b"c"[..], b"d"]]);
        assert!(records(b"a\0b", 2).is_err());
        assert!(records(b"a\0b\0c\0", 2).is_err());
    }

    #[test]
    fn moments() {
        assert_eq!(moment(b"60 +0530"), (SystemTime::UNIX_EPOCH + Duration::from_secs(60), 330));
        assert_eq!(moment(b"60 -0100").1, -60);
        assert_eq!(moment(b"-60 +0000").0, SystemTime::UNIX_EPOCH - Duration::from_secs(60));
        for text in ["", "x", "x +0200x", "99999999999999999999 +0000"] {
            assert_eq!(moment(text.as_bytes()), (SystemTime::UNIX_EPOCH, 0), "{text}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn whole_paths_look_as_windows_writes_them() {
        for (git, shown) in
            [("C:/Users/ann/Git", r"C:\Users\ann\Git"), ("//server/share/bow", r"\\server\share\bow"), ("src/bow.rs", "src/bow.rs")]
        {
            assert_eq!(path(git.as_bytes()).unwrap().to_str(), Some(shown));
        }
    }

    #[test]
    fn nothing_is_none() {
        assert_eq!(id("0".repeat(40).as_bytes()), None);
        assert_eq!(mode(b"000000"), None);
        assert_eq!(mode(b"100644"), Some(0o100_644));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_on_the_way_is_not_followed() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::create_dir(folder.path().join("real")).unwrap();
        std::os::unix::fs::symlink("/etc", folder.path().join("link")).unwrap();
        let find = |name: &str| in_folder(folder.path(), &RepoPath::new(name).unwrap());
        assert_eq!(find("link/passwd"), None);
        assert_eq!(find("link"), Some(folder.path().join("link")));
        assert_eq!(find("real/a"), Some(folder.path().join("real/a")));
    }

    proptest! {
        #[test]
        fn nothing_breaks_them(bytes in proptest::collection::vec(any::<u8>(), 0..80), count in 0_usize..5) {
            let _ = (moment(&bytes), id(&bytes), mode(&bytes), records(&bytes, count));
        }
    }
}
