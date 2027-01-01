//! Files and folders to the system's trash, from where the user can take them back.
//!
//! | System | File | How |
//! | --- | --- | --- |
//! | Linux | `linux.rs` | the freedesktop trash, on whichever disk the file is; in Flatpak the trash portal |
//! | Windows | `windows.rs` | the Recycle Bin, through the shell |
//! | macOS | `macos.rs` | the Finder's trash |
//!
//! Nothing here is meant to delete. What the trash does not take stays where it is, and the answer says so for each path: with [`Why::NoTrash`]
//! where the disk has none, and with [`Why::Refused`] where the desktop does not say why. Only then is there something to ask the user. Should
//! Windows delete something all the same, [`Outcome::deleted`] says that too.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

#[cfg(target_os = "linux")]
#[path = "trash/linux.rs"]
mod here;
#[cfg(target_os = "macos")]
#[path = "trash/macos.rs"]
mod here;
#[cfg(windows)]
#[path = "trash/windows.rs"]
mod here;

/// One that is in the trash now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Went {
    /// Where it was.
    pub path: PathBuf,
    /// Where it is now, if the system says.
    pub now: Option<PathBuf>,
}

/// One that is still where it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stayed {
    /// Where it is.
    pub path: PathBuf,
    /// What stood in the way.
    pub why: Why,
}

/// Why something did not go to the trash.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Why {
    /// There is no trash for it: the disk has none, or it is too large, or its name too long for it.
    #[error("there is no trash here for it")]
    NoTrash,
    /// It is not there any more.
    #[error("it is not there any more")]
    Gone,
    /// The user may not move it.
    #[error("the system does not allow it")]
    Denied,
    /// Another program has it open.
    #[error("another program is using it")]
    InUse,
    /// The desktop could not do it and does not say why. It may be a disk without a trash, or a file that can't be written.
    #[error("the desktop could not move it to the trash")]
    Refused,
    /// A link, in Flatpak: the desktop would take what it leads to.
    #[error("a link can't be moved to the trash from inside of Flatpak")]
    Link,
    /// Anything else, in the system's words.
    #[error("{0}")]
    Other(String),
}

/// How it ended for one that is not where it was.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Done {
    /// It is in the trash, and there if the system says where.
    InTrash(Option<PathBuf>),
    /// The system deleted it, although it was asked for the trash.
    #[cfg_attr(not(windows), allow(dead_code, reason = "only Windows does so"))]
    Deleted,
}

/// What became of each path, in the order they were given.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    /// Those that are in the trash.
    pub went: Vec<Went>,
    /// Those that are not.
    pub stayed: Vec<Stayed>,
    /// Those that Windows deleted for good, although it was asked for the Recycle Bin and had said that it would use it. They can't be taken
    /// back, and the user has to be told.
    pub deleted: Vec<PathBuf>,
}

/// Moves each of `paths`, which are whole ones, to the trash. A link goes itself, not what it leads to.
///
/// One after the other: should the program end in the middle, each path is either in the trash or untouched.
pub async fn to_trash(paths: Vec<PathBuf>) -> Outcome {
    let mut outcome = Outcome::default();
    for path in paths {
        let looked_at = path.clone();
        let done = match blocking(move || check(&looked_at)).await {
            Ok(()) => patiently(|| here::take(&path)).await,
            Err(why) => Err(why),
        };
        match done {
            Ok(Done::InTrash(now)) => outcome.went.push(Went { path, now }),
            Ok(Done::Deleted) => outcome.deleted.push(path),
            Err(why) => outcome.stayed.push(Stayed { path, why }),
        }
    }
    outcome
}

/// The milliseconds after which something in use is tried again.
const IN_USE: [u64; 6] = [50, 100, 200, 400, 800, 1600];

/// Windows moves nothing that a program has open or runs in, were it for a moment: a git that only looks, or a scanner of viruses. So what is in use is tried
/// again for some seconds. Nothing of it has moved then.
async fn patiently<F: Future<Output = Result<Done, Why>>>(take: impl Fn() -> F) -> Result<Done, Why> {
    for wait in IN_USE {
        match take().await {
            Err(Why::InUse) => tokio::time::sleep(Duration::from_millis(wait)).await,
            done => return done,
        }
    }
    take().await
}

fn check(path: &Path) -> Result<(), Why> {
    // `/a/..` has no name, and it is not what stands there that would go.
    if !path.is_absolute() || path.file_name().is_none() {
        return Err(Why::Other("the whole path of a file or folder is needed".to_owned()));
    }
    path.symlink_metadata().map(drop).map_err(|error| why(&error))
}

fn why(error: &std::io::Error) -> Why {
    use std::io::ErrorKind;
    match error.kind() {
        ErrorKind::NotFound | ErrorKind::NotADirectory => Why::Gone,
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => Why::Denied,
        ErrorKind::ResourceBusy | ErrorKind::ExecutableFileBusy => Why::InUse,
        ErrorKind::CrossesDevices => Why::NoTrash,
        _ => Why::Other(error.to_string()),
    }
}

/// Runs `work`, which waits for the disk or the system, on a thread that may wait.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T, Why> + Send + 'static) -> Result<T, Why> {
    tokio::task::spawn_blocking(work).await.unwrap_or_else(|_| Err(Why::Other("the move to the trash broke off".to_owned())))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nothing here gets as far as a trash.
    #[tokio::test]
    async fn what_cannot_go_is_told_one_by_one() {
        let folder = tempfile::tempdir().unwrap();
        let gone = folder.path().join("gone");
        let up = folder.path().join("..");
        let outcome = to_trash(vec![gone.clone(), "relative".into(), up.clone()]).await;
        assert!(outcome.went.is_empty());
        assert_eq!(outcome.stayed[0], Stayed { path: gone, why: Why::Gone });
        for (stayed, path) in outcome.stayed[1..].iter().zip([PathBuf::from("relative"), up]) {
            assert_eq!(stayed.path, path);
            assert!(matches!(stayed.why, Why::Other(_)));
        }
        assert_eq!(to_trash(Vec::new()).await, Outcome::default());
    }

    #[tokio::test(start_paused = true)]
    async fn what_is_in_use_for_a_moment_goes_all_the_same() {
        let tries = std::cell::Cell::new(0);
        let free_after = |times: usize, then: Result<Done, Why>| {
            tries.set(0);
            let tries = &tries;
            patiently(move || {
                tries.set(tries.get() + 1);
                let answer = if tries.get() > times { then.clone() } else { Err(Why::InUse) };
                async { answer }
            })
        };
        assert_eq!(free_after(3, Ok(Done::InTrash(None))).await, Ok(Done::InTrash(None)));
        assert_eq!(tries.get(), 4);
        assert_eq!(free_after(usize::MAX, Err(Why::Gone)).await, Err(Why::InUse), "somebody really works with it");
        assert_eq!(free_after(0, Err(Why::Denied)).await, Err(Why::Denied));
        assert_eq!(tries.get(), 1, "nothing else is tried twice");
    }

    #[test]
    fn errors_are_sorted() {
        use std::io::{Error, ErrorKind};
        assert_eq!(why(&Error::from(ErrorKind::NotFound)), Why::Gone);
        assert_eq!(why(&Error::from(ErrorKind::PermissionDenied)), Why::Denied);
        assert_eq!(why(&Error::from(ErrorKind::ResourceBusy)), Why::InUse);
        assert_eq!(why(&Error::from(ErrorKind::CrossesDevices)), Why::NoTrash);
        assert!(matches!(why(&Error::from(ErrorKind::StorageFull)), Why::Other(_)));
    }
}
