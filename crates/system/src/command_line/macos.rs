//! macOS: a link to the script in the app (packaging/macos/asya-for-git), as GitHub Desktop and VS Code do it. It leads to the new version after an update
//! too, and where the app is gone the link leads nowhere and does nothing.

use std::path::{Path, PathBuf};

use rustix::fs::{StatVfsMountFlags, statvfs};

use super::{NotInstalled, place};
use crate::login;

pub(super) const OFFERED: bool = true;

pub(super) async fn install() -> Result<PathBuf, NotInstalled> {
    let path = login::path().await.or_else(|| std::env::var_os("PATH")).unwrap_or_default();
    let work = move || {
        let program = std::env::current_exe().and_then(|own| own.canonicalize()).map_err(|error| NotInstalled::Other(error.to_string()))?;
        let script = place::script_of(&program).filter(|script| script.is_file()).ok_or(NotInstalled::Incomplete)?;
        if does_not_stay(&script) {
            return Err(NotInstalled::NotInPlace);
        }
        let home = std::env::home_dir().unwrap_or_default();
        place::put(&script, &path, &place::folders(&home))
    };
    tokio::task::spawn_blocking(work).await.map_err(|error| NotInstalled::Other(error.to_string()))?
}

/// Nobody can write to a disk image, nor to the place from which macOS runs an app that was downloaded and never moved (App Translocation).
fn does_not_stay(script: &Path) -> bool {
    statvfs(script).is_ok_and(|disk| disk.f_flag.contains(StatVfsMountFlags::RDONLY))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_can_be_written_to_stays() {
        assert!(!does_not_stay(&std::env::temp_dir()));
        // The system's own volume is sealed.
        assert!(does_not_stay(Path::new("/usr/bin/open")));
    }
}
