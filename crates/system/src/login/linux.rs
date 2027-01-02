//! Linux: the shell is not asked.
//!
//! - The `PATH` of a session has its own places, and a desktop reads them at the sign-in: `~/.profile`, which most display managers run through the login
//!   shell, and `environment.d`, which systemd reads for everything that the session starts. A Mac has neither.
//! - In a Flatpak git runs at the host in the environment of the user's systemd, which is that same one (crates/git/src/run/host.rs).
//! - Asking costs the time of an interactive shell, half a second with nvm, before the first status after every start.
//!
//! So what stands only in `~/.bashrc`, as nvm writes it, is found when the app is started from a terminal, and otherwise not; docs/GUIDE.md says where the
//! line belongs.

use std::{
    ffi::OsString,
    future::{Ready, ready},
};

pub(super) fn ask() -> Ready<Option<OsString>> {
    ready(None)
}
