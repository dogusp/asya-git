//! The editors that are on this computer, and opening a repository or a file in one.
//!
//! Which editors are looked for, and by what they are known on each system, follows the lists of GitHub Desktop (`app/src/lib/editors`,
//! Copyright GitHub, Inc., MIT licence). Terminal editors are not among them: they need a terminal around them, which
//! [`crate::programs::Custom`] can name.

use std::path::{Path, PathBuf};

use crate::programs::{Start, StartError, is_folder};

#[cfg(target_os = "linux")]
#[path = "editors/linux.rs"]
mod here;
#[cfg(target_os = "macos")]
#[path = "editors/macos.rs"]
mod here;
#[cfg(windows)]
#[path = "editors/windows.rs"]
mod here;

/// What Windows' registry says is tested everywhere.
#[cfg(any(test, windows))]
#[path = "editors/installed.rs"]
mod installed;
#[cfg(windows)]
pub(crate) use installed::Installed;

/// An editor on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Editor {
    /// Its name, for people and for the settings: it is the same whenever and wherever the editor is found.
    pub name: String,
    /// Its program; on a Mac its `.app`.
    pub path: PathBuf,
}

impl Editor {
    /// Opens `target`, a whole path of a file or folder.
    ///
    /// # Errors
    ///
    /// [`StartError`].
    pub async fn open(&self, target: &Path) -> Result<(), StartError> {
        is_folder(target).await?;
        Start::new(&self.path, [target.as_os_str().to_owned()]).run().await
    }
}

/// The editors that are there, by name. None is no error: the settings then offer a command of the user's own.
pub async fn find() -> Vec<Editor> {
    let mut found = tokio::task::spawn_blocking(here::find).await.unwrap_or_default();
    found.sort_by_key(|editor| editor.name.to_lowercase());
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whatever this computer has: each is there, and none twice.
    #[tokio::test]
    async fn what_is_found_is_there_and_there_once() {
        let found = find().await;
        for pair in found.windows(2) {
            assert!(pair[0].name.to_lowercase() < pair[1].name.to_lowercase(), "{pair:?}");
        }
        assert!(found.iter().all(|editor| editor.path.is_absolute()));
    }

    #[tokio::test]
    async fn a_path_that_is_not_whole_or_not_there_is_not_handed_on() {
        let editor = Editor { name: "X".to_owned(), path: std::env::current_exe().unwrap() };
        assert!(matches!(editor.open(Path::new("--wait")).await, Err(StartError::NotWhole(_))));
        let gone = std::env::temp_dir().join("asya-for-git-not-there");
        assert!(matches!(editor.open(&gone).await, Err(StartError::NoTarget(_))));
    }
}
