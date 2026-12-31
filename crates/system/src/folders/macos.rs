//! The folders Apple's file system guide names, below the user's library.

use std::{
    io,
    path::{Path, PathBuf},
};

use super::{Folders, REPOSITORIES};
use crate::APP_NAME;

pub(super) fn folders(variable: &dyn Fn(&str) -> Option<PathBuf>) -> Option<Folders> {
    let home = variable("HOME")?;
    let library = home.join("Library");
    let support = library.join("Application Support").join(APP_NAME);
    Some(Folders {
        config: support.join("config"),
        state: support.join("state"),
        cache: library.join("Caches").join(APP_NAME),
        logs: library.join("Logs").join(APP_NAME),
        repositories: home.join(REPOSITORIES),
    })
}

pub(super) fn create_private(folder: &Path) -> io::Result<()> {
    super::create_with_mode(folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_are_below_the_library() {
        let found = folders(&|name| (name == "HOME").then(|| "/Users/ann".into())).unwrap();
        assert_eq!(found.config, Path::new("/Users/ann/Library/Application Support/asya-for-git/config"));
        assert_eq!(found.logs, Path::new("/Users/ann/Library/Logs/asya-for-git"));
        assert_eq!(found.repositories, Path::new("/Users/ann/Git"));
    }
}
