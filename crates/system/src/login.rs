//! Where the user's programs are: the `PATH` that their login shell makes.
//!
//! A program that is started from a desktop has the `PATH` of the session. Where the session knows nothing of what the user wrote into the start files of
//! their shell, hooks, `gpg`, filters and credential helpers of Homebrew, nvm and the like would not be found. Then the shell is asked, once.
//!
//! | System | File | |
//! | --- | --- | --- |
//! | macOS | `macos.rs` | asks: the session of a Mac has only `/usr/bin:/bin:/usr/sbin:/sbin` |
//! | Linux | `linux.rs` | does not ask, for the reasons that stand there |
//! | Windows | `windows.rs` | does not ask: `PATH` is in the registry, and every program has it |
//!
//! **Only `PATH` is taken.** It says where programs are, which is what is missing. Anything else could do harm: `GIT_DIR` or `GIT_CONFIG_*` from a start
//! file would lead git elsewhere, and a start file that runs `ssh-agent` names a new and empty one in `SSH_AUTH_SOCK`, in the place of that of the
//! session, which has the user's keys.

use std::{
    ffi::OsString,
    sync::atomic::{AtomicBool, Ordering},
};

use tokio::{runtime::Handle, sync::OnceCell};

#[cfg(target_os = "linux")]
#[path = "login/linux.rs"]
mod here;
#[cfg(target_os = "macos")]
#[path = "login/macos.rs"]
mod here;
#[cfg(windows)]
#[path = "login/windows.rs"]
mod here;
// How a shell is asked is the same on every Unix, so it is tested on every one.
#[cfg(any(target_os = "macos", all(test, unix)))]
mod shell;
#[cfg(all(test, target_os = "macos"))]
mod without_fork;

static HAS_BEGUN: AtomicBool = AtomicBool::new(false);
static PATH: OnceCell<Option<OsString>> = OnceCell::const_new();

/// Begins to ask, on a thread of `runtime`. Nobody waits but who needs the answer.
pub fn begin(runtime: &Handle) {
    HAS_BEGUN.store(true, Ordering::Release);
    runtime.spawn(async {
        path().await;
    });
}

/// The `PATH` for the programs of the user, once it is known. None: that of this program is right, or nothing better is known. At once if nobody called
/// [`begin`].
pub async fn path() -> Option<OsString> {
    if !HAS_BEGUN.load(Ordering::Acquire) {
        return None;
    }
    PATH.get_or_init(look).await.clone()
}

/// In a task of its own: who waits for the answer may give up, and the shell is still heard to its end.
async fn look() -> Option<OsString> {
    tokio::spawn(here::ask()).await.unwrap_or_else(|error| {
        tracing::error!(%error, "asking the user's shell fell over");
        None
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The only test that begins: it is once for the whole program.
    #[tokio::test]
    async fn nobody_waits_before_it_begins_and_all_hear_the_same_afterwards() {
        assert_eq!(path().await, None);
        begin(&Handle::current());
        let (one, other) = tokio::join!(path(), path());
        assert_eq!(one, other);
        assert_eq!(path().await, one);
        // On a Mac it depends on what started the test.
        #[cfg(not(target_os = "macos"))]
        assert_eq!(one, None);
    }
}
