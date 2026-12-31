//! One folder in the part of the profile that stays on this computer: paths of editors and repositories mean nothing on another one.

use std::{
    io,
    path::{Path, PathBuf},
};

use super::{Folders, REPOSITORIES};
use crate::APP_NAME;

pub(super) fn folders(variable: &dyn Fn(&str) -> Option<PathBuf>) -> Option<Folders> {
    let home = variable("USERPROFILE")?;
    let own = variable("LOCALAPPDATA").unwrap_or_else(|| home.join("AppData").join("Local")).join(APP_NAME);
    Some(Folders {
        config: own.join("config"),
        state: own.join("state"),
        cache: own.join("cache"),
        logs: own.join("logs"),
        repositories: home.join(REPOSITORIES),
    })
}

/// Windows closes a profile to other users, and what is made in it takes that over.
pub(super) fn create_private(folder: &Path) -> io::Result<()> {
    std::fs::create_dir_all(folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_are_in_the_local_part_of_the_profile() {
        let found = folders(&|name| (name == "USERPROFILE").then(|| r"C:\Users\ann".into())).unwrap();
        assert_eq!(found.config, Path::new(r"C:\Users\ann\AppData\Local\asya-for-git\config"));
        assert_eq!(found.repositories, Path::new(r"C:\Users\ann\Git"));
    }
}
