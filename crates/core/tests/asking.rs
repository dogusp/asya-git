//! Questions of `ssh` through the real `git` and the real helper to the user and back, and a command that is stopped in the middle.
//!
//! A script stands in for `ssh`, as the user can name one in `core.sshCommand`: it asks for a passphrase and lets nobody in. The helper is a program of
//! another crate, which `cargo test --workspace` builds beside these tests.

#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::panic, reason = "a failing step of a test is a failing test")]

mod common;

use std::{env, fs, os::unix::fs::PermissionsExt as _, path::PathBuf, time::Duration};

use asya_for_git_core::{About, Command, Event, Outcome, Reply, Repo};
use asya_for_git_model::{Failure, FailureKind, RemoteAddress, RemoteName};
use common::{Setting, Yard, done, yard_of};
use tokio::{task::JoinHandle, time::timeout};
use tokio_util::sync::CancellationToken;

const SOON: Duration = Duration::from_secs(20);
/// A key of ed25519 that is all zeros.
const KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA mara";

/// `target/debug/asya-for-git-helper`; the tests themselves lie somewhere below that folder, where exactly is a matter of the version of cargo.
fn helper() -> PathBuf {
    let this = env::current_exe().unwrap();
    let found = this.ancestors().skip(1).map(|folder| folder.join("asya-for-git-helper")).find(|helper| helper.is_file());
    found.unwrap_or_else(|| panic!("the helper is not built near {}: run `cargo test --workspace`", this.display()))
}

/// A repository whose remote is reached with a key that has a passphrase. What the script is told goes into `told`.
async fn stage() -> (Yard, Repo) {
    let yard = yard_of(&Setting { service: "http://127.0.0.1:9", has_trash: true, helper: Some(helper()), of_the_user: Vec::new() });
    let (key, told) = (yard.path("key"), yard.path("told"));
    fs::write(&key, "an old key").unwrap();
    fs::write(yard.path("key.pub"), KEY).unwrap();
    fs::create_dir(yard.path("bin")).unwrap();
    // Git knows by this name how it is called.
    let ssh = yard.path("bin/ssh");
    let script = format!(
        "#!/bin/sh\nif [ \"$1\" = -V ]; then echo 'OpenSSH_9.9p1, OpenSSL' >&2; exit 0; fi\n\
         said=$(\"$SSH_ASKPASS\" \"Enter passphrase for key '{}': \") || exit 255\n\
         echo \"$said\" >> '{}'\necho 'git@boats.example: Permission denied (publickey).' >&2\nexit 255\n",
        key.display(),
        told.display()
    );
    fs::write(&ssh, script).unwrap();
    fs::set_permissions(&ssh, fs::Permissions::from_mode(0o755)).unwrap();
    yard.configure(&format!("[core]\n\tsshCommand = {}\n", ssh.display()));
    let repo = yard.open(&yard.boat("lamp", &[])).await;
    let address = RemoteAddress::parse("ssh://git@boats.example/harbour/lamp.git").unwrap();
    done(&repo, Command::AddRemote(RemoteName::origin(), address)).await;
    (yard, repo)
}

fn fetching(repo: &Repo, stop: &CancellationToken) -> JoinHandle<Result<Outcome, Failure>> {
    let (repo, stop) = (repo.clone(), stop.clone());
    tokio::spawn(async move { repo.run(Command::Fetch(None), stop).await })
}

/// The questions so far.
fn questions(yard: &Yard) -> Vec<(u64, About)> {
    let events = yard.events.lock().unwrap();
    let asked = |event: &Event| match event {
        Event::Asked { number, about, .. } => Some((*number, about.clone())),
        _ => None,
    };
    events.iter().filter_map(asked).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_passphrase_is_asked_for_once_and_remembered_if_the_user_says_so() {
    let (yard, repo) = stage().await;
    let first = fetching(&repo, &CancellationToken::new());
    yard.until(|| !questions(&yard).is_empty()).await;
    let (number, about) = questions(&yard).remove(0);
    let About::Passphrase { key: Some(key), again: false, .. } = about else { panic!("{about:?}") };
    assert_eq!(key.path, yard.path("key"));
    yard.core.answer(number, Reply::Text { text: "our-words".into(), remember: true }).await;
    let refused = timeout(SOON, first).await.unwrap().unwrap();
    assert!(refused.is_err(), "nobody is let in");
    yard.until(|| yard.heard(&Event::AskedNoMore(number))).await;
    assert_eq!(yard.secrets.keys(), [format!("ssh-passphrase:{}", key.fingerprint.unwrap())]);

    let second = timeout(SOON, fetching(&repo, &CancellationToken::new())).await.unwrap().unwrap();
    assert!(second.is_err());
    assert_eq!(questions(&yard).len(), 1, "the second time it was known");
    assert_eq!(fs::read_to_string(yard.path("told")).unwrap(), "our-words\nour-words\n");
    assert!(!format!("{:?}", yard.events.lock().unwrap()).contains("our-words"));
}

/// The dialog is open, and the user stops the command instead of answering.
#[tokio::test(flavor = "multi_thread")]
async fn a_command_is_stopped_while_it_asks() {
    let (yard, repo) = stage().await;
    let stop = CancellationToken::new();
    let first = fetching(&repo, &stop);
    yard.until(|| !questions(&yard).is_empty()).await;
    assert_eq!(repo.running().unwrap().words, Command::Fetch(None).words());
    stop.cancel();
    let ended = timeout(SOON, first).await.unwrap().unwrap();
    assert_eq!(ended.unwrap_err().kind, FailureKind::Cancelled);
    let (number, _) = questions(&yard).remove(0);
    yard.until(|| yard.heard(&Event::AskedNoMore(number))).await;
    assert!(repo.running().is_none());
    // What comes too late harms nobody, and the next command has its turn.
    yard.core.answer(number, Reply::Text { text: "late".into(), remember: true }).await;
    assert!(yard.secrets.keys().is_empty());
    done(&repo, Command::RemoveRemote(RemoteName::origin())).await;
}
