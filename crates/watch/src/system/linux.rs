//! Linux: inotify, with a watch for every folder.

use std::{borrow::Cow, ffi::OsStr, fs, io, os::unix::ffi::OsStrExt as _, path::Path};

/// Whether one watch covers a folder with all below it.
pub(crate) const WHOLE_TREES: bool = false;

/// What the user has for all programs together, on kernels before 5.11 and where it can't be read.
const USUAL: usize = 8_192;
/// This part of it is ours at most, for each open repository.
const PART: usize = 4;
/// And never more than this many. The kernel holds about 1 KiB for each, so this is about 16 MiB.
const MOST: usize = 16_384;

/// How many folders are watched at most. The rest of the user's watches stays for editors, file managers and whatever else watches files, which
/// fail without a word when none is left.
pub(crate) fn most_folders() -> usize {
    let limit = fs::read_to_string("/proc/sys/fs/inotify/max_user_watches").ok().and_then(|text| text.trim().parse().ok());
    part(limit.unwrap_or(USUAL))
}

fn part(limit: usize) -> usize {
    (limit / PART).min(MOST)
}

/// Whether other computers can change files there: inotify tells only what this one does.
pub(crate) fn is_remote(folder: &Path) -> bool {
    rustix::fs::statfs(folder).is_ok_and(|system| u64::try_from(system.f_type).is_ok_and(is_remote_kind))
}

/// The numbers are those of `linux/magic.h` and of the file systems' own sources.
fn is_remote_kind(kind: u64) -> bool {
    matches!(
        kind,
        0x6969 // NFS
            | 0x517b | 0xfe53_4d42 | 0xff53_4d42 // SMB in its three forms
            | 0x6573_5546 // FUSE: sshfs, rclone and drives of the cloud among them
            | 0x0102_1997 // 9P: the drives of Windows in WSL, folders shared with a virtual machine
            | 0x786f_4256 // folders shared with VirtualBox
            | 0x00c3_6400 // Ceph
            | 0x5346_414f | 0x6b41_4653 // AFS in its two forms
            | 0x7375_7245 // Coda
            | 0x0116_1970 // GFS2
            | 0x7461_636f // OCFS2
            | 0x0bd0_0bd0 // Lustre
    )
}

/// Whether the error says that the user has too many watchers: the kernel gives the number for "too many open files" for it.
pub(crate) fn is_limit(error: &io::Error) -> bool {
    error.raw_os_error() == Some(rustix::io::Errno::MFILE.raw_os_error())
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
    fn others_keep_most_of_the_watches() {
        assert_eq!(part(8_192), 2_048);
        assert_eq!(part(1_048_576), 16_384);
        assert_eq!(part(0), 0);
        assert!(most_folders() <= MOST);
    }

    #[test]
    fn too_many_watchers_are_a_limit() {
        assert!(is_limit(&io::Error::from_raw_os_error(24)) && !is_limit(&io::Error::from_raw_os_error(13)));
    }

    #[test]
    fn a_disk_of_this_computer_is_not_remote() {
        for (kind, is_remote) in [(0xef53, false), (0x9123_683e, false), (0x0102_1994, false), (0x6969, true), (0xff53_4d42, true)] {
            assert_eq!(is_remote_kind(kind), is_remote, "{kind:x}");
        }
        assert!(!is_remote(Path::new("/there/is/nothing/here")));
    }
}
