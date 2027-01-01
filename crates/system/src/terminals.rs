//! The terminals that are on this computer, and opening a repository's folder in one.
//!
//! Which are looked for follows the lists of GitHub Desktop (`app/src/lib/shells`, Copyright GitHub, Inc., MIT licence).

use std::path::{Path, PathBuf};

use crate::programs::{self, Start, StartError};

#[cfg(target_os = "linux")]
#[path = "terminals/linux.rs"]
mod here;
#[cfg(target_os = "macos")]
#[path = "terminals/macos.rs"]
mod here;
#[cfg(windows)]
#[path = "terminals/windows.rs"]
mod here;

/// What stands for the folder as a part of an address.
const ENCODED: &str = "%TARGET_ADDRESS%";

/// How a terminal is told where to begin. It always begins in the folder, too: that is what it is opened for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct How {
    /// With [`PLACEHOLDER`](programs::PLACEHOLDER) or [`ENCODED`] for the folder.
    arguments: &'static [&'static str],
    environment: &'static [(&'static str, &'static str)],
    /// Windows: it is no window of its own.
    needs_console: bool,
}

impl How {
    const fn with(arguments: &'static [&'static str]) -> Self {
        Self { arguments, environment: &[], needs_console: false }
    }

    fn start(self, program: &Path, folder: &Path) -> Start {
        let arguments = self.arguments.iter().map(|argument| match argument.strip_suffix(ENCODED) {
            Some(address) => {
                let folder: String = url::form_urlencoded::byte_serialize(folder.as_os_str().as_encoded_bytes()).collect();
                // In a form a space is `+`, which not everybody takes for one.
                format!("{address}{}", folder.replace('+', "%20")).into()
            }
            None => programs::fill(argument, folder),
        });
        let mut start = Start::new(program, arguments);
        start.environment = self.environment.iter().map(|(name, value)| (*name, (*value).to_owned())).collect();
        start.needs_console = self.needs_console;
        start
    }
}

/// A terminal on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Terminal {
    /// Its name, for people and for the settings.
    pub name: String,
    /// Its program; on a Mac its `.app`, or the program in it.
    pub path: PathBuf,
    how: How,
}

impl Terminal {
    /// Opens a window, or a tab, in `folder`, a whole path. A file is refused.
    ///
    /// # Errors
    ///
    /// [`StartError`].
    pub async fn open(&self, folder: &Path) -> Result<(), StartError> {
        if !programs::is_folder(folder).await? {
            return Err(StartError::NotAFolder(folder.display().to_string()));
        }
        let mut start = self.how.start(&self.path, folder);
        start.folder = Some(folder.to_owned());
        start.run().await
    }
}

/// The terminals that are there, by name.
pub async fn find() -> Vec<Terminal> {
    let mut found = tokio::task::spawn_blocking(here::find).await.unwrap_or_default();
    found.sort_by_key(|terminal| terminal.name.to_lowercase());
    found
}

/// The system's own arguments of all of them are tested here, as far as one can without the programs.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::programs::PLACEHOLDER;

    #[test]
    fn a_folder_is_one_argument_whatever_its_name() {
        let how = How::with(&["--dir", PLACEHOLDER, "--dir=%TARGET_PATH%", "x://new?path=%TARGET_ADDRESS%"]);
        let start = how.start(Path::new("/x"), Path::new("/a b/$(id);+&\"c\""));
        assert_eq!(
            start.arguments,
            ["--dir", "/a b/$(id);+&\"c\"", "--dir=/a b/$(id);+&\"c\"", "x://new?path=%2Fa%20b%2F%24%28id%29%3B%2B%26%22c%22"]
        );
    }

    #[tokio::test]
    async fn only_a_folder_with_its_whole_path_is_opened() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("a");
        std::fs::write(&file, "").unwrap();
        let terminal = Terminal { name: "X".to_owned(), path: folder.path().join("not-there.exe"), how: How::with(&[PLACEHOLDER]) };
        // A whole path begins with `/` or a letter and `:`, so it is never an option.
        assert!(matches!(terminal.open(Path::new("-e")).await, Err(StartError::NotWhole(_))));
        assert!(matches!(terminal.open(&file).await, Err(StartError::NotAFolder(_))));
        assert!(matches!(terminal.open(&folder.path().join("b")).await, Err(StartError::NoTarget(_))));
        assert!(matches!(terminal.open(folder.path()).await, Err(StartError::NoProgram(_))));
    }

    #[tokio::test]
    async fn what_is_found_has_a_whole_path_and_a_name_of_its_own() {
        let found = find().await;
        assert!(found.iter().all(|terminal| terminal.path.is_absolute()));
        for pair in found.windows(2) {
            assert_ne!(pair[0].name, pair[1].name);
        }
    }
}
