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

/// The SHA-256 of a text, written as [`hash_of_file`] writes it.
pub(crate) fn hash_of(content: &[u8]) -> String {
    hex(&Sha256::digest(content))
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

/// How a system reads names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Names {
    /// Byte by byte.
    Plain,
    /// Without dots and spaces at the end, without a difference between large and small letters, and with a short name of its own for many files.
    Windows,
    /// Without characters that can't be seen, and mostly without a difference between large and small letters.
    Mac,
}

const HERE: Names = if cfg!(windows) {
    Names::Windows
} else if cfg!(target_os = "macos") {
    Names::Mac
} else {
    Names::Plain
};

/// Whether a part of a path is something else than a file or folder of this name to the system: the folder around it, another file, a device, a drive or stream,
/// or the repository's own `.git`, which is no content of it. Git refuses the same (`verify_path`, and on Windows `is_valid_win32_path`), but a list can come from
/// a repository that another program wrote.
fn leads_elsewhere(part: &[u8], names: Names) -> bool {
    match names {
        Names::Plain => part == b".git",
        Names::Windows => {
            // `bow. ` is `bow` there, so the file that is found is another one of the repository.
            let is_cut = part.last().is_some_and(|last| matches!(last, b'.' | b' '));
            leads_out(part) || is_cut || is_device(part) || part.iter().any(|byte| *byte < b' ' || b"<>\"|?*".contains(byte))
        }
        Names::Mac => std::str::from_utf8(part).is_ok_and(|text| {
            let seen: String = text.chars().filter(|letter| !is_passed_over(*letter)).collect();
            matches!(seen.as_str(), "." | "..") || seen.eq_ignore_ascii_case(".git")
        }),
    }
}

/// Whether a part of a path would be another place on Windows: the folder around it, a drive, a stream, a folder of its own (`a\..\b`), or the repository's own `.git`. The other
/// names that Windows can't have only fail there.
fn leads_out(part: &[u8]) -> bool {
    uncut(part).is_empty() || part.iter().any(|byte| b":\\".contains(byte)) || is_gits(part)
}

/// What Windows leaves of a name.
fn uncut(part: &[u8]) -> &[u8] {
    let end = part.iter().rposition(|byte| !matches!(byte, b'.' | b' ')).map_or(0, |last| last + 1);
    &part[..end]
}

/// `.git` under one of the names that NTFS has for it (`is_ntfs_dotgit` in Git's `path.c`): with dots and spaces behind it, with a stream, and the short one.
fn is_gits(part: &[u8]) -> bool {
    let name = uncut(part.split(|&byte| byte == b':').next().unwrap_or_default());
    [&b".git"[..], b"git~1"].iter().any(|git| name.eq_ignore_ascii_case(git))
}

/// The same for `.gitmodules` (`is_ntfs_dotgitmodules`): `gitmod~1`, or a shorter beginning of `gi7eba` if many names begin like that.
fn is_list_of_submodules(part: &[u8]) -> bool {
    let name = uncut(part.split(|&byte| byte == b':').next().unwrap_or_default()).to_ascii_lowercase();
    name == b".gitmodules"
        || split_once(&name, b'~').is_some_and(|(begin, number)| {
            let is_number = !number.is_empty() && number.iter().all(u8::is_ascii_digit);
            is_number && (begin == b"gitmod" || (!begin.is_empty() && b"gi7eba".starts_with(begin)))
        })
}

/// What becomes of a name that goes into an index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Entering {
    /// Git takes it as it is.
    AsItIs,
    /// Git for Windows refuses it, but it only is a name that Windows can't have, such as `aux.c`. Whoever wants to write such a file fails.
    Unasked,
    /// Written to the disk it could be another file, maybe one of Git's own. Git refuses these by itself, and nobody may tell it not to.
    Never,
}

/// Git looks at a name only while it enters an index (`verify_path` in `read-cache.c`). Nothing looks at it again when files are written out of that index: `checkout`,
/// `checkout-index` and `reset` take the names that stand there (`entry.c`, `builtin/checkout.c` and `unpack-trees.c` of 2.47 never ask), and the last look of Git for Windows,
/// `is_valid_win32_path` when a file is opened, knows devices and characters but neither `git~1` nor a `\`. An index of ours is seen by hooks, and a hook may well run
/// `git checkout -- .`. So here it is decided what may come in past that first look.
pub(crate) fn entering(path: &RepoPath, is_link: bool) -> Entering {
    entering_as(path.as_bytes(), is_link, HERE)
}

fn entering_as(path: &[u8], is_link: bool, names: Names) -> Entering {
    let parts = || path.split(|&byte| byte == b'/');
    // Git looks for these on every system, also behind a `\`.
    let is_gits_own = path.split(|byte| b"/\\".contains(byte)).any(|part| is_gits(part) || (is_link && is_list_of_submodules(part)));
    if is_gits_own || (names == Names::Windows && parts().any(leads_out)) {
        Entering::Never
    } else if names == Names::Windows && parts().any(|part| leads_elsewhere(part, names)) {
        Entering::Unasked
    } else {
        Entering::AsItIs
    }
}

/// Whether Windows takes this for one of its devices, in whatever folder: `NUL`, and also `nul.txt` and `nul .txt`. Each of the numbers stands also for its
/// superscript (learn.microsoft.com/windows/win32/fileio/naming-a-file), which Git does not look at.
fn is_device(part: &[u8]) -> bool {
    let name = part.split(|byte| b".:".contains(byte)).next().unwrap_or_default().trim_ascii_end();
    let is = |device: &[u8]| name.eq_ignore_ascii_case(device);
    if [&b"CON"[..], b"PRN", b"AUX", b"NUL", b"CONIN$", b"CONOUT$"].into_iter().any(is) {
        return true;
    }
    let Some((port, number)) = name.split_at_checked(3) else { return false };
    let is_number = matches!(number, [b'1'..=b'9']) || ["\u{b9}", "\u{b2}", "\u{b3}"].iter().any(|raised| raised.as_bytes() == number);
    is_number && (port.eq_ignore_ascii_case(b"COM") || port.eq_ignore_ascii_case(b"LPT"))
}

/// The file system of macOS takes names with and without these for the same.
const fn is_passed_over(letter: char) -> bool {
    matches!(letter, '\u{200c}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{206a}'..='\u{206f}' | '\u{feff}')
}

/// Whether this system has no file of this name: it can't have it, or takes it for another one. That says nothing about the file in the repository, so nobody may
/// read it as "deleted".
pub(crate) fn has_no_such_name(path: &RepoPath) -> bool {
    path.as_bytes().split(|&byte| byte == b'/').any(|part| leads_elsewhere(part, HERE) || self::path(part).is_none())
}

/// Where a file of a repository lies on this computer. None if it would lie anywhere but among its files: if this system can't have such a name
/// or takes it for another one, such as `.git`, or if a folder on the way is a link. Git never follows one there, as it could lead out of
/// the repository.
#[must_use]
pub fn in_folder(root: &Path, path: &RepoPath) -> Option<PathBuf> {
    if has_no_such_name(path) { None } else { placed(root, path) }
}

/// The same for whoever goes by what is missing. None only if a folder on the way is a link: then the file is gone.
///
/// # Errors
/// `NoSuchName` if this system has no file of this name.
pub(crate) fn in_folder_or_gone(root: &Path, path: &RepoPath) -> Result<Option<PathBuf>, Failure> {
    if has_no_such_name(path) { Err(no_such_name(path)) } else { Ok(placed(root, path)) }
}

/// It is told with the name, as nobody finds the file otherwise.
pub(crate) fn no_such_name(path: &RepoPath) -> Failure {
    Failure::new(FailureKind::NoSuchName(path.clone()))
}

/// The same for whoever looks for what could be dangerous: what lies under `.git` is found too.
pub(crate) fn placed(root: &Path, path: &RepoPath) -> Option<PathBuf> {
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

    #[test]
    fn no_name_means_something_else_to_the_system() {
        use Names::{Mac, Plain, Windows};
        let cases: [(&str, &[Names]); 43] = [
            (".git", &[Plain, Windows, Mac]),
            (".GIT", &[Windows, Mac]),
            (".git. .", &[Windows]),
            ("GIT~1", &[Windows]),
            (".git::$INDEX_ALLOCATION", &[Windows]),
            ("c:", &[Windows]),
            ("a\\..\\b", &[Windows]),
            (".. ", &[Windows]),
            ("...", &[Windows]),
            (" ", &[Windows]),
            (".g\u{200c}it", &[Mac]),
            (".\u{feff}.", &[Windows, Mac]),
            // A file like any other, though nobody sees its name.
            ("\u{202e}", &[]),
            (".gitignore", &[]),
            (".github", &[]),
            ("git", &[]),
            ("git~10", &[]),
            ("a..b", &[]),
            ("bow. ", &[Windows]),
            ("bow.", &[Windows]),
            ("bow ", &[Windows]),
            (" bow", &[]),
            (".bow", &[]),
            ("bow?", &[Windows]),
            ("bow\u{1}", &[Windows]),
            ("NUL", &[Windows]),
            ("nul.txt", &[Windows]),
            ("Aux .tar.gz", &[Windows]),
            ("con", &[Windows]),
            ("PRN.", &[Windows]),
            ("conin$", &[Windows]),
            ("CONOUT$.log", &[Windows]),
            ("com1", &[Windows]),
            ("LPT9.c", &[Windows]),
            ("COM\u{b2}.c", &[Windows]),
            ("lpt\u{b3}", &[Windows]),
            ("null", &[]),
            ("console.rs", &[]),
            ("com", &[]),
            ("com0", &[]),
            ("com10", &[]),
            ("common", &[]),
            ("a.nul", &[]),
        ];
        for (part, refusing) in cases {
            for names in [Plain, Windows, Mac] {
                assert_eq!(leads_elsewhere(part.as_bytes(), names), refusing.contains(&names), "{part:?} {names:?}");
            }
        }
        assert!(!leads_elsewhere(b"\xff", Mac), "no name there at all");
    }

    /// What a hook could write out of our index must not be anything else than a file of this name.
    #[test]
    fn only_names_that_windows_merely_can_not_have_enter_past_git() {
        use Entering::{AsItIs, Never, Unasked};
        use Names::{Mac, Plain, Windows};
        let cases = [
            ("bow.c", AsItIs, AsItIs),
            ("aux.c", AsItIs, Unasked),
            ("sails/COM1", AsItIs, Unasked),
            ("bow. ", AsItIs, Unasked),
            ("a?*\"<>|", AsItIs, Unasked),
            ("a\u{1}", AsItIs, Unasked),
            ("sub/.gitignore", AsItIs, AsItIs),
            ("git~2/config", AsItIs, AsItIs),
            // Ordinary names elsewhere.
            ("a\\..\\b", AsItIs, Never),
            ("a\\b", AsItIs, Never),
            ("a:b", AsItIs, Never),
            ("c:/a", AsItIs, Never),
            (".. /a", AsItIs, Never),
            (".../a", AsItIs, Never),
            (" /a", AsItIs, Never),
            // Git refuses these on every system.
            ("git~1/config", Never, Never),
            ("sub/GIT~1", Never, Never),
            (".GIT/config", Never, Never),
            (".git. ./config", Never, Never),
            (".git::$INDEX_ALLOCATION/config", Never, Never),
            ("a\\.git\\config", Never, Never),
            ("aux.c/git~1 ", Never, Never),
        ];
        for (name, elsewhere, on_windows) in cases {
            for is_link in [false, true] {
                let of = |names| entering_as(name.as_bytes(), is_link, names);
                assert_eq!((of(Plain), of(Mac), of(Windows)), (elsewhere, elsewhere, on_windows), "{name:?}");
            }
        }
        for name in [".gitmodules", "sub/.GITMODULES. ", "gitmod~1", "GI7EBA~1", "gi7~1234", ".gitmodules:x"] {
            assert_eq!(entering_as(name.as_bytes(), true, Windows), Never, "{name}");
            assert_ne!(entering_as(name.split(':').next().unwrap().as_bytes(), false, Windows), Never, "{name}");
        }
        for name in ["gitmod~", "gitmod~x", "gimmick~1", "~1", ".gitmodules2"] {
            assert_eq!(entering_as(name.as_bytes(), true, Windows), AsItIs, "{name}");
        }
    }

    #[test]
    fn what_is_gits_own_is_no_file_of_the_repository() {
        let root = Path::new("boat");
        let find = |name: &str| in_folder(root, &RepoPath::new(name).unwrap());
        assert_eq!((find(".git/config"), find("sub/.git")), (None, None));
        assert_eq!(find("sub/.gitignore"), Some(root.join("sub").join(".gitignore")));
        assert!(placed(root, &RepoPath::new("sub/.git/x").unwrap()).is_some(), "the look for programs leaves nothing out");
    }

    proptest! {
        /// Whatever leads out of its place on Windows stays out, and what git takes needs no help.
        #[test]
        fn nothing_enters_that_leads_out(name in "[a. :\\\\/~1gitGIT?]{1,16}") {
            let entering = entering_as(name.as_bytes(), false, Names::Windows);
            let parts = || name.split('/');
            if parts().any(|part| part.contains(['\\', ':']) || part.trim_end_matches(['.', ' ']).is_empty()) {
                prop_assert_eq!(entering, Entering::Never);
            }
            let is_strange = parts().any(|part| leads_elsewhere(part.as_bytes(), Names::Windows));
            prop_assert_eq!(entering == Entering::AsItIs, !is_strange);
        }

        /// Whatever a part is made of: as the system reads it, it stays where it is.
        #[test]
        fn no_path_leads_out(path in "([.~: a-zA-Z\\\\\u{200c}\u{feff}]{1,6}/){0,3}[.gitGIT~1 \u{200c}]{1,8}") {
            let Ok(path) = RepoPath::new(path) else { return Ok(()) };
            let root = Path::new("boat");
            let Some(place) = in_folder(root, &path) else { return Ok(()) };
            let below = place.strip_prefix(root).unwrap();
            prop_assert!(below.components().all(|part| matches!(part, std::path::Component::Normal(_))));
            prop_assert!(!below.components().any(|part| part.as_os_str() == ".git"));
        }

        #[test]
        fn nothing_breaks_them(bytes in proptest::collection::vec(any::<u8>(), 0..80), count in 0_usize..5) {
            let _ = (moment(&bytes), id(&bytes), mode(&bytes), records(&bytes, count));
        }
    }
}
