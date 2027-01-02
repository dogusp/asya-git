//! Operations that are stopped at any moment, that meet each other, and that the system refuses.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failing step of a test is a failing test")]

mod common;

use std::time::Duration;

#[cfg(target_os = "linux")]
use asya_for_git_git::Gone;
#[cfg(unix)]
use asya_for_git_git::{Asking, Git, Install};
use asya_for_git_git::{Carry, Control, MergeKind, ResetKind, Switch};
#[cfg(unix)]
use asya_for_git_model::StashOrigin;
use asya_for_git_model::{Failure, FailureKind, RefName};
#[cfg(target_os = "linux")]
use common::trash;
use common::{Harbour, branch, kind, read, request, status};
#[cfg(unix)]
use common::{commit, object};

/// Stopped a little later each time, from before the start to after the end. Whatever was reached, it is one of the two states and never one between them.
#[tokio::test]
async fn stopped_at_any_moment_it_is_done_or_not() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    for number in 0..40 {
        boat.write(&format!("file {number}"), "1\n");
    }
    boat.write("own", "1\n");
    boat.commit("One");
    boat.git(&["checkout", "-q", "-b", "side"]);
    for number in 0..40 {
        boat.write(&format!("file {number}"), "side\n");
    }
    boat.write("new", "side\n");
    let side = boat.commit("Side");
    boat.git(&["checkout", "-q", "main"]);
    boat.write("else", "main\n");
    let main = boat.commit("Main");
    boat.write("own", "work\n");
    let repository = harbour.open(&boat).await;
    let name = RefName::new("refs/heads/side").unwrap();
    for what in 0..3 {
        for delay in (0..240).step_by(20) {
            let control = Control::default();
            let stop = async {
                tokio::time::sleep(Duration::from_millis(delay)).await;
                control.cancel.cancel();
            };
            let work = async {
                let answer: Result<(), Failure> = match what {
                    0 => repository.merge(&name, &side, MergeKind::Merge, true, &control).await.map(|_| ()),
                    1 => repository.switch(&Switch::Branch(branch("side")), Carry::Stash { replace: false }, &control).await.map(|_| ()),
                    _ => repository.reset(&side, &main, ResetKind::Hard, &control).await.map(|_| ()),
                };
                answer
            };
            let (answer, ()) = tokio::join!(work, stop);
            let now = status(&repository).await;
            assert_eq!(now.operation, None, "{what} {delay}");
            if let Some(lock) = repository.look_at_lock(&boat.git_dir().join("index.lock")) {
                // The one gap that is git's own; the test below says what becomes of the work then. Any other lock has an owner or a content.
                assert!(lock.path.metadata().unwrap().len() == 0 && !boat.git_dir().join("index~pid.lock").exists(), "{what} {delay}");
                repository.remove_lock(&lock, &Control::default()).await.unwrap();
                boat.git(&["reset", "-q", "--hard", main.as_str()]);
                boat.git(&["stash", "clear"]);
                boat.write("own", "work\n");
                continue;
            }
            if answer.is_ok() {
                assert_ne!(boat.id("HEAD"), main);
                boat.git(&["checkout", "-q", "-f", "main"]);
                boat.git(&["reset", "-q", "--hard", main.as_str()]);
                boat.git(&["stash", "clear"]);
                boat.write("own", "work\n");
            } else {
                assert_eq!(kind(answer), FailureKind::Cancelled, "{what} {delay}");
                let changed: Vec<_> = now.changes.iter().map(|change| change.path.to_string()).collect();
                assert_eq!(
                    (boat.id("HEAD"), changed, read(&boat, "own").as_str()),
                    (main.clone(), vec!["own".to_owned()], "work\n"),
                    "{what} {delay}"
                );
                assert_eq!(repository.stashes().await.unwrap(), [], "{what} {delay}");
            }
        }
    }
}

/// Is git until the command that changes the files. That one it stops at, until it is asked to end, and ends as git does when the wish comes right after it has made its lock.
#[cfg(unix)]
const ENDS_AT_ITS_LOCK: &str = r#"#!/bin/sh
case "$*" in
*"merge --progress"*|*"switch --no-guess"*|*"reset --keep"*) ;;
*) exec 'GIT' "$@" ;;
esac
trap ': >.git/index.lock; trap - TERM; kill -TERM $$' TERM
: >'FOLDER/waits'
while :; do sleep 0.01; done
"#;

/// Git makes its lock, and only then it notes that the lock has to go when it is ended, and writes its number (`create_tempfile_mode` and `lock_file`). In between, the lock stays and nobody
/// can tell whose it is, so we don't remove it either. The user does, and then all the work is there or comes back.
#[cfg(unix)]
#[tokio::test]
async fn work_comes_back_when_git_was_ended_right_after_it_made_its_lock() {
    for what in ["merge", "switch", "reset"] {
        let harbour = Harbour::new();
        let boat = harbour.init("a", &[]);
        boat.write("x", "1\n");
        boat.write("own", "1\n");
        boat.commit("One");
        boat.git(&["checkout", "-q", "-b", "side"]);
        boat.write("x", "side\n");
        let side = boat.commit("Side");
        boat.git(&["checkout", "-q", "main"]);
        boat.write("else", "main\n");
        let main = boat.commit("Main");
        boat.write("own", "work\n");

        let (real, waits) = (harbour.git().await.program().display().to_string(), harbour.path("waits"));
        let script = ENDS_AT_ITS_LOCK.replace("GIT'", &format!("{real}'")).replace("FOLDER", &harbour.path("").display().to_string());
        std::fs::write(harbour.path("git"), script).unwrap();
        common::can_run(&harbour.path("git"));
        let git = Git::find(Install { program: Some(harbour.path("git")), ..harbour.install() }).await.unwrap();
        let repository = common::open(&git, &boat.root).await;
        let control = Control::default();
        let stop = async {
            while !waits.exists() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            control.cancel.cancel();
        };
        let work = async {
            let name = RefName::new("refs/heads/side").unwrap();
            match what {
                "merge" => repository.merge(&name, &side, MergeKind::Merge, true, &control).await.map(|_| ()),
                "switch" => repository.switch(&Switch::Branch(branch("side")), Carry::Stash { replace: false }, &control).await.map(|_| ()),
                _ => repository.reset(&side, &main, ResetKind::Hard, &control).await.map(|_| ()),
            }
        };
        let (answer, ()) = tokio::join!(work, stop);
        assert!(matches!(kind(answer), FailureKind::Cancelled | FailureKind::Locked(_)), "{what}");
        assert_eq!(boat.id("HEAD"), main, "{what}");

        let lock = repository.look_at_lock(&boat.git_dir().join("index.lock")).unwrap();
        repository.remove_lock(&lock, &Control::default()).await.unwrap();
        // With the real git again, as the next time.
        let repository = harbour.open(&boat).await;
        if let Some(stash) = repository.stashes().await.unwrap().first() {
            assert_eq!(stash.origin, StashOrigin::Ours(branch("main")), "{what}");
            repository.unstash(&stash.commit, &Control::default()).await.unwrap();
        }
        assert_eq!((boat.id("HEAD"), read(&boat, "own").as_str(), read(&boat, "x").as_str()), (main, "work\n", "1\n"), "{what}");
    }
}

/// The system can end git at any moment, and on Windows we do when somebody stops it. What it had locked is free again, and a lock of somebody else is not.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_git_that_was_ended_hard_leaves_no_lock() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    let first = boat.commit("One");
    boat.write("a", "2\n");
    // All refs that are about to change are locked now.
    let script = "[ \"$1\" = prepared ] && [ -e .git/refs/heads/main.lock ] || exit 0; (cd .git; find . -name '*.lock' >seen; : >config.lock); kill -KILL $PPID";
    common::hook(&boat, "reference-transaction", script);
    let repository = harbour.open(&boat).await;
    assert!(commit(&repository, "Two", &["a"]).await.is_err());
    let locks = || {
        let found = std::process::Command::new("find").arg(boat.git_dir()).args(["-name", "*.lock", "-printf", "%P\n"]).output().unwrap();
        String::from_utf8(found.stdout).unwrap()
    };
    assert!(read(&boat, ".git/seen").contains("./refs/heads/main.lock\n"), "{}", read(&boat, ".git/seen"));
    assert_eq!(locks(), "config.lock\n");
    std::fs::remove_file(boat.git_dir().join("config.lock")).unwrap();
    std::fs::remove_file(boat.git_dir().join("hooks/reference-transaction")).unwrap();
    assert_eq!((boat.id("HEAD"), read(&boat, "a").as_str()), (first, "2\n"));
    commit(&repository, "Two", &["a"]).await.unwrap();
}

#[tokio::test]
async fn two_at_once_come_one_after_the_other() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.commit("One");
    boat.write("a", "a\n");
    boat.write("b", "b\n");
    let (first, second) = (harbour.open(&boat).await, harbour.open(&boat).await);
    let (one, two) = (request(&first, "A", &["a"]).await, request(&second, "B", &["b"]).await);
    let control = Control::default();
    let (one, two) = tokio::join!(first.commit(&one, &control), second.commit(&two, &control));
    let failed = [one, two].into_iter().filter_map(Result::err).map(|failure| failure.kind).collect::<Vec<_>>();
    // Both had seen the same commit, so the later one is not made on something its user never saw.
    assert_eq!(failed, [FailureKind::ChangedMeanwhile]);
    assert_eq!(boat.git(&["rev-list", "--count", "HEAD"]), "2");
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn names_that_are_no_text() {
    use std::os::unix::ffi::OsStrExt as _;
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.commit("One");
    let name = std::ffi::OsStr::from_bytes(b"-\xff\n*");
    std::fs::write(boat.root.join(name), "1\n").unwrap();
    let repository = harbour.open(&boat).await;
    let change = status(&repository).await.changes.remove(0);
    let mut wanted = request(&repository, "Two", &[]).await;
    wanted.files = vec![asya_for_git_git::Picked { file: (&change).into(), part: asya_for_git_git::Part::Whole }];
    repository.commit(&wanted, &Control::default()).await.unwrap();
    assert_eq!(status(&repository).await.changes, []);
    std::fs::write(boat.root.join(name), "2\n").unwrap();
    let to_trash = trash(harbour.path("trash"));
    let changes = status(&repository).await.changes;
    repository.discard(&changes, Gone::Trash(&to_trash), &Control::default()).await.unwrap();
    assert_eq!(std::fs::read(boat.root.join(name)).unwrap(), b"1\n");
}

#[cfg(unix)]
#[tokio::test]
async fn a_folder_that_may_not_be_written() {
    use std::{fs, os::unix::fs::PermissionsExt as _};
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("folder/a", "1\n");
    let first = boat.commit("One");
    boat.write("folder/a", "2\n");
    let second = boat.commit("Two");
    let folder = boat.root.join("folder");
    let allow = |mode| fs::set_permissions(&folder, fs::Permissions::from_mode(mode)).unwrap();
    allow(0o555);
    if fs::write(folder.join("try"), "").is_ok() {
        // Whoever is root may write everywhere, and then there is nothing to see here.
        allow(0o755);
        return;
    }
    let repository = harbour.open(&boat).await;
    let ended = repository.reset(&first, &second, ResetKind::Hard, &Control::default()).await;
    allow(0o755);
    assert!(ended.is_err());
    assert_eq!((boat.id("HEAD"), read(&boat, "folder/a").as_str()), (second, "2\n"));
    boat.write("folder/a", "3\n");
    commit(&repository, "Three", &["folder/a"]).await.unwrap();
    assert!(repository.merge_preview(&object(&first), &object(&boat.id("HEAD"))).await.is_ok());
}

/// A hook of the repository runs with every commit and merge here. It learns nothing of a sign-in, and it sees what the user has in the environment.
#[cfg(unix)]
#[tokio::test]
async fn hooks_of_local_work_get_no_way_to_a_sign_in() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    boat.commit("One");
    boat.git(&["checkout", "-q", "-b", "side"]);
    boat.write("b", "side\n");
    let side = boat.commit("Side");
    boat.git(&["checkout", "-q", "main"]);
    for name in ["pre-commit", "pre-merge-commit"] {
        common::hook(&boat, name, &format!("env >.git/seen-{name}"));
    }
    boat.write("a", "2\n");
    let install = Install { of_the_user: vec![("BOAT_OF_THE_USER".into(), Some("lamp".into()))], ..harbour.install() };
    let repository = common::open(&Git::find(install).await.unwrap(), &boat.root).await;
    let asking =
        Asking { helper: "/nowhere/helper".into(), address: "address-of-the-app".into(), key: "one-time".into(), settings: Vec::new() };
    let control = Control { asking: Some(asking), ..Control::default() };
    let wanted = request(&repository, "Two", &["a"]).await;
    repository.commit(&wanted, &control).await.unwrap();
    let name = RefName::new("refs/heads/side").unwrap();
    repository.merge(&name, &side, MergeKind::Merge, true, &control).await.unwrap();
    for name in ["pre-commit", "pre-merge-commit"] {
        let seen = read(&boat, &format!(".git/seen-{name}"));
        assert!(seen.contains("BOAT_OF_THE_USER=lamp"), "{name}");
        for ours in ["address-of-the-app", "one-time", "/nowhere/helper"] {
            assert!(!seen.contains(ours), "{name} {ours}");
        }
    }
}
