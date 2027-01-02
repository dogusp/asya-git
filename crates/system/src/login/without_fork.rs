//! On a Mac `fork` can stand still for ever in a program with several threads (`crates/git/src/run/process/unix.rs`). What has to run `pthread_atfork` tells whether anybody used it.
#![allow(unsafe_code, reason = "there is no safe interface to `pthread_atfork`")]
#![allow(clippy::unwrap_used, reason = "a failing step of a test is a failing test")]

use std::{cell::Cell, ffi::c_int, path::Path, process::Command, sync::Once, time::Duration};

use asya_for_git_git::{Git, Install};

thread_local! {
    /// It runs on the thread that calls `fork`, so other tests don't count.
    static FORKS: Cell<u32> = const { Cell::new(0) };
}

unsafe extern "C" {
    fn pthread_atfork(prepare: Option<extern "C" fn()>, parent: Option<extern "C" fn()>, child: Option<extern "C" fn()>) -> c_int;
}

extern "C" fn count() {
    FORKS.set(FORKS.get() + 1);
}

fn listen() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        // SAFETY: the function lives as long as the program and only counts in a cell of its own thread.
        assert_eq!(unsafe { pthread_atfork(Some(count), None, None) }, 0);
    });
}

#[tokio::test]
async fn git_and_the_shell_are_started_without_fork() {
    listen();
    // Rust's library looks for a program in a `PATH` that was set for it only after `fork`. So this shows that the counting works.
    assert!(Command::new("true").env("PATH", "/usr/bin").status().unwrap().success());
    assert_eq!(FORKS.replace(0), 1);

    Git::find(Install::default()).await.unwrap();
    assert_eq!(FORKS.get(), 0, "git");
    super::shell::ask(Path::new("/bin/sh"), Path::new("/"), Duration::from_secs(20)).await.unwrap();
    assert_eq!(FORKS.get(), 0, "the shell");
    crate::programs::detach(Command::new("/usr/bin/true").env("PATH", "/usr/bin")).await.unwrap();
    assert_eq!(FORKS.get(), 0, "a program of the user");
}
