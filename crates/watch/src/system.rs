//! What each system does its own way when files are watched.

#[cfg(target_os = "linux")]
#[path = "system/linux.rs"]
mod here;
#[cfg(target_os = "macos")]
#[path = "system/macos.rs"]
mod here;
#[cfg(windows)]
#[path = "system/windows.rs"]
mod here;

pub(crate) use here::{WHOLE_TREES, bytes, is_limit, is_remote, most_folders};
