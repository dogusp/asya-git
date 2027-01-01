//! The user stops something in the middle: nothing of theirs is lost, nothing is half done, and the same goes through afterwards.
//!
//! A script stands in for `ssh`. It starts the other side of git on this computer and, while a file `hold` is there, stops in the middle of the pack.

#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::panic, reason = "a failing step of a test is a failing test")]

mod common;

use std::{
    fs,
    os::unix::fs::PermissionsExt as _,
    path::{Path, PathBuf},
    time::Duration,
};

use asya_for_git_core::{CloneRequest, Command, Outcome, Repo, Switch};
use asya_for_git_model::{Failure, FailureKind, RemoteAddress, RemoteName, Revision};
use common::{Yard, branch, commit, done, run, yard};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

/// More than the script lets through, and nothing that could be packed smaller.
fn noise(mut seed: u64) -> Vec<u8> {
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed.to_le_bytes()
    };
    (0..100_000).flat_map(|_| next()).collect()
}

fn address() -> RemoteAddress {
    RemoteAddress::parse("ssh://git@boats.example/harbour/far.git").unwrap()
}

/// A remote behind the script, with a large file in it, and its folder.
fn far(yard: &Yard) -> PathBuf {
    let far = yard.boat("far", &[("a", "one\n")]);
    fs::write(far.join("large"), noise(1)).unwrap();
    yard.git(&far, &["add", "large"]);
    yard.git(&far, &["commit", "-q", "-m", "large"]);
    // It is pushed to, as to a bare one.
    yard.git(&far, &["config", "core.bare", "true"]);
    fs::create_dir(yard.path("bin")).unwrap();
    let ssh = yard.path("bin/ssh");
    let part = format!("dd bs=1 count=100000 2>/dev/null; : > '{}'; sleep 60", yard.path("middle").display());
    let script = format!(
        "#!/bin/sh\nif [ \"$1\" = -V ]; then echo 'OpenSSH_9.9p1, OpenSSL' >&2; exit 0; fi\nfor last; do :; done\n\
         case \"$last\" in *receive-pack*) what=receive-pack ;; *) what=upload-pack ;; esac\n\
         if [ ! -e '{hold}' ]; then exec git $what '{far}'; fi\n\
         if [ $what = upload-pack ]; then git upload-pack '{far}' | {{ {part}; }}; else {{ {part}; }} | git receive-pack '{far}'; fi\n",
        hold = yard.path("hold").display(),
        far = far.join(".git").display(),
    );
    fs::write(&ssh, script).unwrap();
    fs::set_permissions(&ssh, fs::Permissions::from_mode(0o755)).unwrap();
    yard.configure(&format!("[core]\n\tsshCommand = {}\n", ssh.display()));
    far
}

/// Runs it until this file is there, and stops it then.
async fn stopped(yard: &Yard, repo: &Repo, command: Command, middle: &Path) -> Result<Outcome, Failure> {
    let stop = CancellationToken::new();
    let running = tokio::spawn({
        let (repo, stop) = (repo.clone(), stop.clone());
        async move { repo.run(command, stop).await }
    });
    yard.until(|| middle.exists() || running.is_finished()).await;
    if !middle.exists() {
        panic!("it ended before its middle: {:?}", running.await);
    }
    stop.cancel();
    timeout(Duration::from_secs(20), running).await.unwrap().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_fetch_and_a_push_are_stopped_in_the_middle_and_go_through_later() {
    let yard = yard();
    let far = far(&yard);
    let root = yard.boat("lamp", &[("a", "one\n")]);
    fs::write(root.join("large"), noise(2)).unwrap();
    let repo = yard.open(&root).await;
    done(&repo, Command::AddRemote(RemoteName::origin(), address())).await;
    done(&repo, commit("ours")).await;
    fs::write(root.join("open"), "not committed\n").unwrap();
    let (ours, theirs) = (yard.git(&root, &["rev-parse", "HEAD"]), yard.git(&far, &["rev-parse", "main"]));
    let (hold, middle) = (yard.path("hold"), yard.path("middle"));

    fs::write(&hold, "").unwrap();
    let ended = stopped(&yard, &repo, Command::Fetch(None), &middle).await;
    assert_eq!(ended.unwrap_err().kind, FailureKind::Cancelled);
    assert_eq!(yard.git(&root, &["for-each-ref", "refs/remotes"]), "");
    assert!(repo.running().is_none());
    fs::remove_file(&hold).unwrap();
    done(&repo, Command::Fetch(None)).await;
    assert_eq!(yard.git(&root, &["rev-parse", "origin/main"]), theirs);

    // A branch of its own, as the two histories have nothing in common.
    let create = Command::CreateBranch { name: branch("ours"), from: None, follow: false, switch: Some(asya_for_git_core::Carry::Bring) };
    done(&repo, create).await;
    fs::remove_file(&middle).unwrap();
    fs::write(&hold, "").unwrap();
    let publish = || Command::Publish(RemoteName::origin(), branch("ours"));
    let ended = stopped(&yard, &repo, publish(), &middle).await;
    assert_eq!(ended.unwrap_err().kind, FailureKind::Cancelled);
    assert_eq!(yard.git(&far, &["for-each-ref", "--format=%(refname)"]), "refs/heads/main");
    fs::remove_file(&hold).unwrap();
    done(&repo, publish()).await;
    assert_eq!(yard.git(&far, &["rev-parse", "ours"]), ours);
    assert_eq!(fs::read_to_string(root.join("open")).unwrap(), "not committed\n");
    yard.git(&root, &["fsck", "--connectivity-only"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_clone_that_is_stopped_leaves_nothing_behind() {
    let yard = yard();
    let far = far(&yard);
    let folder = yard.path("here");
    let request = || CloneRequest { address: address(), folder: folder.clone(), branch: None, submodules: false };
    fs::write(yard.path("hold"), "").unwrap();
    let stop = CancellationToken::new();
    let cloning = yard.core.clone_repository(1, request(), None, stop.clone());
    let stopping = async {
        yard.until(|| yard.path("middle").exists()).await;
        stop.cancel();
    };
    let (ended, ()) = timeout(Duration::from_secs(40), async { tokio::join!(cloning, stopping) }).await.unwrap();
    assert_eq!(ended.unwrap_err().kind, FailureKind::Cancelled);
    assert!(!folder.exists());
    assert!(yard.store.state().repositories().is_empty());

    fs::remove_file(yard.path("hold")).unwrap();
    yard.core.clone_repository(2, request(), None, CancellationToken::new()).await.unwrap();
    assert_eq!(yard.git(&folder, &["rev-parse", "HEAD"]), yard.git(&far, &["rev-parse", "main"]));
}

/// Of three commits one is made again already when the user stops it. All of it is as it was before then.
#[tokio::test(flavor = "multi_thread")]
async fn a_rebase_that_is_stopped_in_the_middle_goes_back_to_its_beginning() {
    let yard = yard();
    let root = yard.boat("lamp", &[("a", "one\n")]);
    let middle = yard.path("middle");
    // It runs for each commit that is made again, and for those of the terminal, which have nothing to wait for yet.
    let script = format!(
        "[ -e '{hold}' ] || exit 0\n[ -e '{one}' ] || {{ : > '{one}'; exit 0; }}\n: > '{middle}'; sleep 60",
        hold = yard.path("hold").display(),
        one = yard.path("one").display(),
        middle = middle.display(),
    );
    common::hook(&root, "prepare-commit-msg", &script);
    let add = |name: &str| {
        fs::write(root.join(name), format!("{name}\n")).unwrap();
        yard.git(&root, &["add", name]);
        yard.git(&root, &["commit", "-q", "-m", name]);
    };
    yard.git(&root, &["branch", "bow"]);
    add("main");
    yard.git(&root, &["symbolic-ref", "HEAD", "refs/heads/bow"]);
    yard.git(&root, &["reset", "-q", "--hard"]);
    for name in ["b", "c", "d"] {
        add(name);
    }
    let repo = yard.open(&root).await;
    let before = yard.git(&root, &["rev-parse", "HEAD"]);
    fs::write(root.join("open"), "not committed\n").unwrap();
    fs::write(yard.path("hold"), "").unwrap();
    let onto = Command::Rebase(Revision::Ref(branch("main").to_ref()));
    let ended = stopped(&yard, &repo, onto.clone(), &middle).await;
    assert_eq!(ended.unwrap_err().kind, FailureKind::Cancelled);
    assert_eq!(yard.git(&root, &["rev-parse", "HEAD"]), before);
    assert_eq!(yard.git(&root, &["symbolic-ref", "--short", "HEAD"]), "bow");
    assert_eq!(yard.git(&root, &["status", "--porcelain"]), "?? open");
    assert!(repo.status().unwrap().operation.is_none() && repo.running().is_none());

    fs::remove_file(yard.path("hold")).unwrap();
    assert!(matches!(run(&repo, onto).await, Ok(Outcome::Done(_))));
    assert_eq!(yard.git(&root, &["log", "--format=%s"]), "d\nc\nb\nmain\nfirst");
    done(&repo, Command::Switch { to: Switch::Branch(branch("main")), carry: Some(asya_for_git_core::Carry::Bring) }).await;
    assert_eq!(fs::read_to_string(root.join("open")).unwrap(), "not committed\n");
}
