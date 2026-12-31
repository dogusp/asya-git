//! Windows: `ReadDirectoryChangesW`, which tells of whole trees.

use std::{
    borrow::Cow,
    ffi::OsStr,
    io,
    path::{Component, Path, Prefix},
};

/// Whether one watch covers a folder with all below it.
pub(crate) const WHOLE_TREES: bool = true;

/// Whole trees need no limit.
pub(crate) fn most_folders() -> usize {
    usize::MAX
}

/// Whether it is on another computer, which tells not every change, and not always. `folder` is a real path: there a drive with a letter that
/// leads to another computer stands with that one's name.
pub(crate) fn is_remote(folder: &Path) -> bool {
    matches!(folder.components().next(), Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::UNC(..) | Prefix::VerbatimUNC(..)))
}

/// Whether the error says that the user has too many watchers. Here none does.
pub(crate) fn is_limit(_error: &io::Error) -> bool {
    false
}

/// The bytes of a name as Git has them. None: Git can't have it, as it is no Unicode.
pub(crate) fn bytes(name: &OsStr) -> Option<Cow<'_, [u8]>> {
    name.to_str().map(|name| name.as_bytes().into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_share_is_remote() {
        assert!(is_remote(Path::new(r"\\?\UNC\harbour\boats\heron")) && is_remote(Path::new(r"\\harbour\boats")));
        assert!(!is_remote(Path::new(r"\\?\C:\Users\mara")) && !is_remote(Path::new(r"C:\Users\mara")));
    }
}
