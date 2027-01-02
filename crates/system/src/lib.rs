//! What Linux, Windows and macOS each do their own way, one small interface for each matter and behind it one file for each system
//! (docs/ARCHITECTURE.md §11). The rest of Asya for Git names no system.
//!
//! | Module | What |
//! | --- | --- |
//! | [`secrets`] | the credential store |
//! | [`trash`] | files and folders to the trash |
//! | [`folders`] | where settings, state, cache and log are |
//! | [`open`] | links, files and folders with the user's programs |
//! | [`editors`], [`terminals`] | which are there, and starting them |
//! | [`login`] | the `PATH` of the user's login shell, where the session doesn't have it |
//! | [`command_line`] | the command `asya-for-git` for the terminal, where no package puts it there |
//! | [`programs`] | starting a program of the user's own choice |
//! | [`notify`] | notifications and the click on them |
//! | [`appearance`] | dark or light, accent, contrast, motion |
//! | [`single`] | one running program |
//! | [`tty`] | letting go of the terminal the app was started from |

pub mod appearance;
pub mod command_line;
pub mod editors;
pub mod folders;
pub mod login;
pub mod notify;
pub mod open;
pub mod programs;
pub mod secrets;
pub mod single;
pub mod terminals;
pub mod trash;
pub mod tty;

#[cfg(target_os = "linux")]
mod linux;

/// Whether the app is in Flatpak's sandbox. Git runs at the host there, whose `/usr` the sandbox does not see.
#[must_use]
pub fn is_flatpak() -> bool {
    #[cfg(target_os = "linux")]
    let is_it = linux::is_flatpak();
    #[cfg(not(target_os = "linux"))]
    let is_it = false;
    is_it
}

/// The name of the application where a system files things by a name: desktop entry, credential store, D-Bus, notifications.
pub const APP_ID: &str = "io.github.dogusp.asya-for-git";

/// The name of the application's folders and programs.
pub const APP_NAME: &str = "asya-for-git";
