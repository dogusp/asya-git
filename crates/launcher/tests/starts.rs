//! The command in its place beside an app. A script stands for the app, so this runs where scripts are programs; on Windows packaging/windows/test.sh tries
//! the real ones.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::panic)]

use std::{
    fs,
    os::unix::fs::PermissionsExt as _,
    path::Path,
    process::{Command, Output},
    thread::sleep,
    time::{Duration, Instant},
};

/// Writes down what it was started with, in one go, and stays, as the app does.
const APP: &str = r#"#!/bin/sh
if [ "$1" = --version ]; then echo "Asya for Git 0"; echo noise >&2; exit 3; fi
here=$(dirname "$0")
{ echo "$#"; for word; do echo "$word"; done; pwd -P; } > "$here/half"
mv "$here/half" "$here/told"
sleep 20
"#;

fn told(folder: &Path) -> Vec<String> {
    let began = Instant::now();
    loop {
        if let Ok(told) = fs::read_to_string(folder.join("told")) {
            fs::remove_file(folder.join("told")).unwrap();
            return told.lines().map(str::to_owned).collect();
        }
        assert!(began.elapsed() < Duration::from_secs(20), "the app was not started");
        sleep(Duration::from_millis(20));
    }
}

/// One test: a program that another thread is just writing could not be started.
#[test]
fn it_starts_the_app_and_gives_the_terminal_back() {
    // In the folder of the build, where the program itself can get a second name.
    let yard = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let folder = yard.path().canonicalize().unwrap();
    fs::create_dir(folder.join("bin")).unwrap();
    fs::create_dir(folder.join("a b")).unwrap();
    let command = folder.join("bin/asya-for-git");
    fs::hard_link(env!("CARGO_BIN_EXE_asya-for-git-launcher"), &command).unwrap();
    let run = |words: &[&str]| -> Output { Command::new(&command).args(words).current_dir(&folder).output().unwrap() };
    let complaint = |output: &Output| String::from_utf8_lossy(&output.stderr).into_owned();

    let without = run(&[]);
    assert_eq!(without.status.code(), Some(1));
    assert!(complaint(&without).contains("Install it again"));

    let app = folder.join("asya-for-git");
    fs::write(&app, APP).unwrap();
    fs::set_permissions(&app, fs::Permissions::from_mode(0o755)).unwrap();

    let here = folder.to_str().unwrap();
    let address = "https://git.example/mara/boat.git?a=1&b=%20";
    for (words, wanted) in [(&[][..], vec!["0", here]), (&["a b"][..], vec!["1", "a b", here]), (&[address][..], vec!["1", address, here])]
    {
        let began = Instant::now();
        let output = run(words);
        assert!(output.status.success(), "{}", complaint(&output));
        assert!(began.elapsed() < Duration::from_secs(15), "it waited for the app");
        assert_eq!(told(&folder), wanted);
    }

    let version = run(&["--version"]);
    assert_eq!((version.status.code(), &version.stdout[..], &version.stderr[..]), (Some(1), &b"Asya for Git 0\n"[..], &b"noise\n"[..]));

    for words in [&["--help"][..], &[""], &["a b", "a b"], &["--version", "x"]] {
        let output = run(words);
        assert_eq!(output.status.code(), Some(2), "{words:?}");
        assert!(complaint(&output).starts_with("usage: "));
    }
    let nowhere = run(&["not there"]);
    assert_eq!(nowhere.status.code(), Some(1));
    assert_eq!(complaint(&nowhere), "asya-for-git: there is no such folder: not there\n");
    assert!(!folder.join("told").exists());
}
