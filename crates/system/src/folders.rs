//! Where Asya for Git keeps what: the folders each system has for it, open to the user alone.

use std::{
    ffi::OsString,
    io,
    path::{Path, PathBuf},
};

#[cfg(target_os = "macos")]
#[path = "folders/macos.rs"]
mod here;
#[cfg(target_os = "linux")]
#[path = "folders/linux.rs"]
mod here;
#[cfg(windows)]
#[path = "folders/windows.rs"]
mod here;

/// The folder below the user's own where clones go when nothing else was chosen. Not below "Documents": iCloud and `OneDrive` take that along to
/// other computers, and half of a repository that is still on its way is a damaged one.
const REPOSITORIES: &str = "Git";

/// The folders. None of them has to be there yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folders {
    /// Settings.
    pub config: PathBuf,
    /// What the app remembers from one start to the next.
    pub state: PathBuf,
    /// What can go at any time.
    pub cache: PathBuf,
    /// The log.
    pub logs: PathBuf,
    /// Where new and cloned repositories go when nothing else was chosen. It is the user's, not ours: [`Folders::create`] leaves it alone.
    pub repositories: PathBuf,
}

/// The system does not say where the user's own folder is.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the system does not say where your home folder is")]
pub struct NoHome;

impl Folders {
    /// Those of the user this program runs for.
    ///
    /// # Errors
    ///
    /// [`NoHome`].
    pub fn of_this_user() -> Result<Self, NoHome> {
        Self::from_variables(|name| std::env::var_os(name))
    }

    fn from_variables(variable: impl Fn(&str) -> Option<OsString>) -> Result<Self, NoHome> {
        // An empty or relative one counts as none: it would lead into whatever folder the program was started in.
        here::folders(&|name| variable(name).map(PathBuf::from).filter(|path| path.is_absolute())).ok_or(NoHome)
    }

    /// Makes the four that are ours, and closes them to everybody but the user.
    ///
    /// # Errors
    ///
    /// What the system says when one can't be made.
    pub fn create(&self) -> io::Result<()> {
        [&self.config, &self.state, &self.cache, &self.logs].into_iter().try_for_each(|folder| create_private(folder))
    }
}

/// Makes `folder`, with all above it, and closes it to everybody but the user.
///
/// # Errors
///
/// What the system says.
pub fn create_private(folder: &Path) -> io::Result<()> {
    here::create_private(folder)
}

/// The folders on macOS and Linux are closed by their mode.
#[cfg(unix)]
fn create_with_mode(folder: &Path) -> io::Result<()> {
    use std::{
        fs::{DirBuilder, Permissions},
        os::unix::fs::{DirBuilderExt as _, PermissionsExt as _},
    };
    DirBuilder::new().recursive(true).mode(0o700).create(folder)?;
    // It may have been there with other rights.
    if std::fs::metadata(folder)?.permissions().mode() & 0o077 != 0 {
        std::fs::set_permissions(folder, Permissions::from_mode(0o700))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_a_home_there_are_none() {
        assert_eq!(Folders::from_variables(|_| None), Err(NoHome));
        assert_eq!(Folders::from_variables(|_| Some("relative".into())), Err(NoHome));
        assert_eq!(Folders::from_variables(|_| Some(OsString::new())), Err(NoHome));
    }

    #[test]
    fn all_are_made_but_the_users_own() {
        let root = tempfile::tempdir().unwrap();
        let folders = Folders {
            config: root.path().join("a/b"),
            state: root.path().join("a/c"),
            cache: root.path().join("d"),
            logs: root.path().join("a/c/logs"),
            repositories: root.path().join("Git"),
        };
        folders.create().unwrap();
        folders.create().unwrap();
        for folder in [&folders.config, &folders.state, &folders.cache, &folders.logs] {
            assert!(folder.is_dir());
        }
        assert!(!folders.repositories.exists());
    }

    #[cfg(unix)]
    #[test]
    fn nobody_else_may_look_in() {
        use std::os::unix::fs::PermissionsExt as _;
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("open");
        std::fs::create_dir(&folder).unwrap();
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        for folder in [folder, root.path().join("new")] {
            create_private(&folder).unwrap();
            assert_eq!(std::fs::metadata(folder).unwrap().permissions().mode() & 0o777, 0o700);
        }
    }

    #[test]
    fn a_file_in_the_way_is_told() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("a"), "").unwrap();
        assert!(create_private(&root.path().join("a/b")).is_err());
    }
}
