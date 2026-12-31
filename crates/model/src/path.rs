//! Paths inside a repository.

use std::{ffi::OsString, fmt};

use crate::bytes::{NotOnThisSystem, is_hidden, shown, to_os_string};

/// The path of a file in a repository, from its root, with `/` between its parts: exactly the bytes Git gave. It never leaves the repository.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RepoPath(Box<[u8]>);

/// Why a path is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PathError {
    /// There is nothing in it, or nothing between two slashes.
    #[error("the path has an empty part")]
    Empty,
    /// It starts at the root of the disk.
    #[error("the path does not start in the repository")]
    Absolute,
    /// It has `.` or `..` in it.
    #[error("the path leaves the repository")]
    Leaves,
    /// It has a NUL.
    #[error("the path has a character no path can have")]
    Nul,
}

impl RepoPath {
    /// Takes a path as Git writes it with `-z`. A slash at the end, which Git puts after a folder, is kept away.
    ///
    /// # Errors
    /// If it is empty, absolute or would leave the repository.
    pub fn new(bytes: impl Into<Vec<u8>>) -> Result<Self, PathError> {
        let mut bytes = bytes.into();
        if bytes.first() == Some(&b'/') {
            return Err(PathError::Absolute);
        }
        if bytes.last() == Some(&b'/') {
            bytes.pop();
        }
        if bytes.contains(&0) {
            return Err(PathError::Nul);
        }
        for part in bytes.split(|&b| b == b'/') {
            match part {
                b"" => return Err(PathError::Empty),
                b"." | b".." => return Err(PathError::Leaves),
                _ => {}
            }
        }
        Ok(Self(bytes.into_boxed_slice()))
    }

    /// The bytes.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// As an argument for a program, after `--`.
    ///
    /// # Errors
    /// On Windows, if it is not Unicode.
    pub fn to_argument(&self) -> Result<OsString, NotOnThisSystem> {
        to_os_string(&self.0)
    }

    /// The last part, for people.
    #[must_use]
    pub fn file_name(&self) -> String {
        shown(self.split().1)
    }

    /// Everything before the last part, with its slash, for people. Empty at the root.
    #[must_use]
    pub fn folder(&self) -> String {
        shown(self.split().0)
    }

    /// What stands after the last dot of the name, in small letters. None for `.gitignore` and for a name without a dot.
    #[must_use]
    pub fn extension(&self) -> Option<String> {
        let name = self.split().1;
        let dot = name.iter().rposition(|&b| b == b'.')?;
        if dot == 0 || dot + 1 == name.len() {
            return None;
        }
        std::str::from_utf8(&name[dot + 1..]).ok().map(str::to_lowercase)
    }

    /// Whether a part of it is hidden from the eye, so that it could be taken for another path.
    #[must_use]
    pub fn has_hidden_characters(&self) -> bool {
        std::str::from_utf8(&self.0).map_or(true, |text| text.chars().any(is_hidden))
    }

    fn split(&self) -> (&[u8], &[u8]) {
        let at = self.0.iter().rposition(|&b| b == b'/').map_or(0, |slash| slash + 1);
        self.0.split_at(at)
    }
}

impl fmt::Display for RepoPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&shown(&self.0))
    }
}

impl fmt::Debug for RepoPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "RepoPath({self})")
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn parts_for_people() {
        let path = RepoPath::new("src/fold/paper.RS").unwrap();
        assert_eq!(path.folder(), "src/fold/");
        assert_eq!(path.file_name(), "paper.RS");
        assert_eq!(path.extension().as_deref(), Some("rs"));
        assert_eq!(RepoPath::new("README").unwrap().folder(), "");
        assert_eq!(RepoPath::new(".gitignore").unwrap().extension(), None);
        assert_eq!(RepoPath::new("a.").unwrap().extension(), None);
    }

    #[test]
    fn a_folder_loses_its_slash() {
        assert_eq!(RepoPath::new("new/").unwrap().as_bytes(), b"new");
    }

    #[test]
    fn nothing_leaves_the_repository() {
        for (text, error) in [
            ("", PathError::Empty),
            ("a//b", PathError::Empty),
            ("a//", PathError::Empty),
            ("/etc/passwd", PathError::Absolute),
            ("/", PathError::Absolute),
            ("..", PathError::Leaves),
            ("a/../b", PathError::Leaves),
            ("./a", PathError::Leaves),
            ("a\0b", PathError::Nul),
        ] {
            assert_eq!(RepoPath::new(text), Err(error), "{text:?}");
        }
    }

    #[test]
    fn hidden_characters_are_told() {
        assert!(RepoPath::new("a\u{202e}b").unwrap().has_hidden_characters());
        assert!(RepoPath::new(b"a\xff".to_vec()).unwrap().has_hidden_characters());
        assert!(!RepoPath::new("süß.txt").unwrap().has_hidden_characters());
    }

    proptest! {
        #[test]
        fn what_is_taken_is_kept_to_the_byte(bytes in proptest::collection::vec(any::<u8>(), 0..40)) {
            if let Ok(path) = RepoPath::new(bytes.clone()) {
                let whole = bytes.strip_suffix(b"/").unwrap_or(&bytes);
                prop_assert_eq!(path.as_bytes(), whole);
                prop_assert!(!whole.split(|&b| b == b'/').any(|part| part == b".."));
                let _ = (path.file_name(), path.folder(), path.extension());
            }
        }
    }
}
