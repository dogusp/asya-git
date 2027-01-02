//! The command `asya-for-git` for the terminal, which opens a folder or an address.
//!
//! | System | File | How it comes there |
//! | --- | --- | --- |
//! | Linux | `linux.rs` | the package has it in `/usr/bin`; a Flatpak and an AppImage have a way of their own (docs/GUIDE.md) |
//! | Windows | `windows.rs` | the installer puts its folder into the user's `PATH` (packaging/windows/asya-for-git.iss) |
//! | macOS | `macos.rs` | an app is only dragged to its place, so the user asks for it in the app |

use std::path::PathBuf;

#[cfg(target_os = "linux")]
#[path = "command_line/linux.rs"]
mod here;
#[cfg(target_os = "macos")]
#[path = "command_line/macos.rs"]
mod here;
#[cfg(windows)]
#[path = "command_line/windows.rs"]
mod here;
// Only a Mac needs it. It is the same on every Unix, so it is tested on every one.
#[cfg(any(target_os = "macos", all(test, unix)))]
mod place;

/// Whether the app puts it there itself. Where not, nothing in the window offers it.
pub const OFFERED: bool = here::OFFERED;

/// Why it is not there.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotInstalled {
    /// The package brings it.
    #[error("The command asya-for-git comes with the package.")]
    OfThePackage,
    /// The app runs from the disk image, or macOS runs a copy of it that is gone afterwards.
    #[error("Move Asya for Git into the folder Applications and start it from there. Then the command can be installed.")]
    NotInPlace,
    /// Its script is missing beside the program.
    #[error("A part of Asya for Git is missing. Install it again.")]
    Incomplete,
    /// Something else has the name already, and stays.
    #[error("{} is already there and is not from Asya for Git.", .0.display())]
    Taken(PathBuf),
    /// No folder of the user's `PATH` can be written to without an administrator.
    #[error("Without an administrator nothing can be written into {}.", .folder.display())]
    NeedsAdministrator {
        /// Where it belongs then.
        folder: PathBuf,
        /// What does it in a terminal, which asks for the password.
        line: String,
    },
    /// Anything else, in the system's words.
    #[error("The system said: {0}")]
    Other(String),
}

/// Puts the command into a folder of the user's `PATH`, or renews it, and gives its place. Nobody is asked for a password.
///
/// # Errors
///
/// [`NotInstalled`].
pub async fn install() -> Result<PathBuf, NotInstalled> {
    here::install().await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_a_mac_offers_it() {
        assert_eq!(OFFERED, cfg!(target_os = "macos"));
        // A test is no app: nothing is written on a Mac either.
        let wanted = if OFFERED { NotInstalled::Incomplete } else { NotInstalled::OfThePackage };
        assert_eq!(install().await, Err(wanted));
    }
}
