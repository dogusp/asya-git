//! macOS: `FSEvents`, which tells of whole trees.

use std::{borrow::Cow, ffi::OsStr, io, os::unix::ffi::OsStrExt as _, path::Path};

/// Whether one watch covers a folder with all below it.
pub(crate) const WHOLE_TREES: bool = true;

/// `MNT_LOCAL` of `sys/mount.h`.
const LOCAL: u32 = 0x1000;

/// Whole trees need no limit.
pub(crate) fn most_folders() -> usize {
    usize::MAX
}

/// Whether other computers can change files there: the system tells only what this one does.
pub(crate) fn is_remote(folder: &Path) -> bool {
    rustix::fs::statfs(folder).is_ok_and(|system| system.f_flags & LOCAL == 0)
}

/// Whether the error says that the user has too many watchers. Here none does.
pub(crate) fn is_limit(_error: &io::Error) -> bool {
    false
}

/// The bytes of a name as Git has them. None: Git can't have it.
#[allow(clippy::unnecessary_wraps, reason = "Windows has names without")]
pub(crate) fn bytes(name: &OsStr) -> Option<Cow<'_, [u8]>> {
    Some(name.as_bytes().into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disk_of_this_computer_is_not_remote() {
        assert!(!is_remote(Path::new("/")));
    }
}
