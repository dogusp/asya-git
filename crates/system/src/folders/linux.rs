//! The XDG Base Directory specification. In Flatpak the variables lead into the app's own folder; the home folder is the user's.

use std::{
    io,
    path::{Path, PathBuf},
};

use super::{Folders, REPOSITORIES};
use crate::APP_NAME;

pub(super) fn folders(variable: &dyn Fn(&str) -> Option<PathBuf>) -> Option<Folders> {
    let home = variable("HOME")?;
    let below = |name, default| variable(name).unwrap_or_else(|| home.join(default)).join(APP_NAME);
    let state = below("XDG_STATE_HOME", ".local/state");
    Some(Folders {
        config: below("XDG_CONFIG_HOME", ".config"),
        cache: below("XDG_CACHE_HOME", ".cache"),
        logs: state.join("logs"),
        state,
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
    fn the_defaults_are_those_of_the_specification() {
        let found = folders(&|name| (name == "HOME").then(|| "/home/ann".into())).unwrap();
        assert_eq!(found.config, Path::new("/home/ann/.config/asya-for-git"));
        assert_eq!(found.state, Path::new("/home/ann/.local/state/asya-for-git"));
        assert_eq!(found.cache, Path::new("/home/ann/.cache/asya-for-git"));
        assert_eq!(found.logs, Path::new("/home/ann/.local/state/asya-for-git/logs"));
        assert_eq!(found.repositories, Path::new("/home/ann/Git"));
    }

    #[test]
    fn the_variables_come_first() {
        let found = folders(&|name| Some(Path::new("/x").join(name))).unwrap();
        assert_eq!(found.config, Path::new("/x/XDG_CONFIG_HOME/asya-for-git"));
        assert_eq!(found.repositories, Path::new("/x/HOME/Git"));
    }
}
