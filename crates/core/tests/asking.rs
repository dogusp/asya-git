//! Questions of `ssh` through the real `git` and the real helper to the user and back, and a command that is stopped in the middle.
//!
//! A script stands in for `ssh`, as the user can name one in `core.sshCommand`: it asks for a passphrase and lets nobody in. The helper is a program of
//! another crate, which `cargo test --workspace` builds beside these tests.

#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::panic, reason = "a failing step of a test is a failing test")]

mod common;

use std::{env, fs, path::PathBuf, time::Duration};

use asya_for_git_core::{About, Command, Event, Outcome, Reply, Repo};
use asya_for_git_model::{Failure, FailureKind, RemoteAddress, RemoteName};
use asya_for_git_system::secrets::SecretStoreError;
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
    let key = yard.path("key");
    fs::write(&key, "an old key").unwrap();
    fs::write(yard.path("key.pub"), KEY).unwrap();
    fs::create_dir(yard.path("bin")).unwrap();
    ssh_does(
        &yard,
        &format!(
            "said=$(\"$SSH_ASKPASS\" \"Enter passphrase for key '{}': \") || exit 255\n\
             echo \"$said\" >> '{}'\necho 'git@boats.example: Permission denied (publickey).' >&2\nexit 255\n",
            key.display(),
            yard.path("told").display()
        ),
    );
    yard.configure(&format!("[core]\n\tsshCommand = {}\n", yard.path("bin/ssh").display()));
    let repo = yard.open(&yard.boat("lamp", &[])).await;
    let address = RemoteAddress::parse("ssh://git@boats.example/harbour/lamp.git").unwrap();
    done(&repo, Command::AddRemote(RemoteName::origin(), address)).await;
    (yard, repo)
}

/// What stands in for `ssh` does this from now on. Git knows by this name how it is called.
fn ssh_does(yard: &Yard, what: &str) {
    let ssh = yard.path("bin/ssh");
    fs::write(&ssh, format!("#!/bin/sh\nif [ \"$1\" = -V ]; then echo 'OpenSSH_9.9p1, OpenSSL' >&2; exit 0; fi\n{what}")).unwrap();
    common::can_run(&ssh);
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

/// What was told without being asked for, of this repository or of none.
fn told_beside(yard: &Yard) -> Vec<Failure> {
    let events = yard.events.lock().unwrap();
    events.iter().filter_map(|event| if let Event::Background(_, failure) = event { Some(failure.clone()) } else { None }).collect()
}

/// The credential store is locked by the time the answer comes. The passphrase serves this once, and the user hears that it is asked for again.
#[tokio::test(flavor = "multi_thread")]
async fn a_passphrase_that_could_not_be_stored_still_serves_and_is_told() {
    let (yard, repo) = stage().await;
    let first = fetching(&repo, &CancellationToken::new());
    yard.until(|| !questions(&yard).is_empty()).await;
    let (number, _) = questions(&yard).remove(0);
    yard.secrets.set_failure(Some(SecretStoreError::Denied));
    yard.core.answer(number, Reply::Text { text: "our-words".into(), remember: true }).await;
    assert!(timeout(SOON, first).await.unwrap().unwrap().is_err(), "nobody is let in");
    assert_eq!(fs::read_to_string(yard.path("told")).unwrap(), "our-words\n");
    let told = told_beside(&yard);
    assert!(told.len() == 1 && told[0].details.starts_with("The passphrase is not remembered"), "{told:?}");
    assert!(!format!("{:?}", yard.events.lock().unwrap()).contains("our-words"));

    yard.secrets.set_failure(None);
    assert!(yard.secrets.keys().is_empty());
    let stop = CancellationToken::new();
    let second = fetching(&repo, &stop);
    yard.until(|| questions(&yard).len() == 2).await;
    stop.cancel();
    assert_eq!(timeout(SOON, second).await.unwrap().unwrap().unwrap_err().kind, FailureKind::Cancelled);
}

/// A store that does not open asks the user to unlock it, and one who said no is not asked again in the same run.
#[tokio::test(flavor = "multi_thread")]
async fn a_store_that_does_not_open_is_asked_once_in_a_run() {
    let (yard, repo) = stage().await;
    let question = format!("\"$SSH_ASKPASS\" \"Enter passphrase for key '{}': \"", yard.path("key").display());
    ssh_does(&yard, &format!("{question} > /dev/null || exit 255\n{question} > /dev/null\nexit 255\n"));
    yard.secrets.set_failure(Some(SecretStoreError::Denied));
    let first = fetching(&repo, &CancellationToken::new());
    for (count, is_again) in [(1, false), (2, true)] {
        yard.until(|| questions(&yard).len() == count).await;
        let (number, about) = questions(&yard).remove(count - 1);
        assert!(matches!(about, About::Passphrase { again, .. } if again == is_again), "{about:?}");
        yard.core.answer(number, Reply::Text { text: "a-guess".into(), remember: false }).await;
    }
    assert!(timeout(SOON, first).await.unwrap().unwrap().is_err());
    assert_eq!(yard.secrets.failed(), 1);
}

/// Somebody else may answer in the place of the server. That is no question to say yes to.
#[tokio::test(flavor = "multi_thread")]
async fn a_host_key_that_changed_is_a_failure_and_no_question() {
    let (yard, repo) = stage().await;
    ssh_does(
        &yard,
        "echo '@    WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!     @' >&2\n\
         echo 'Host key for boats.example has changed and you have requested strict checking.' >&2\n\
         echo 'Host key verification failed.' >&2\nexit 255\n",
    );
    let refused = timeout(SOON, fetching(&repo, &CancellationToken::new())).await.unwrap().unwrap();
    assert_eq!(refused.unwrap_err().kind, FailureKind::HostChanged("boats.example".into()));
    assert!(questions(&yard).is_empty());
}

/// Here `ssh` itself would take a yes: the key of the name is right, and another one is known for the address.
#[tokio::test(flavor = "multi_thread")]
async fn a_host_key_that_differs_from_that_of_the_address_gets_no_yes() {
    let (yard, repo) = stage().await;
    ssh_does(
        &yard,
        &format!(
            "\"$SSH_ASKPASS\" \"Warning: the ED25519 host key for 'boats.example' differs from the key for the IP address '192.0.2.1'\n\
             Offending key for IP in /k:4\n\
             Are you sure you want to continue connecting (yes/no)? \" > '{}'\n\
             echo 'Host key verification failed.' >&2\nexit 255\n",
            yard.path("told").display()
        ),
    );
    let refused = timeout(SOON, fetching(&repo, &CancellationToken::new())).await.unwrap().unwrap();
    assert!(refused.is_err());
    yard.until(|| told_beside(&yard).iter().any(|failure| failure.kind == FailureKind::HostChanged("boats.example".into()))).await;
    assert!(questions(&yard).is_empty());
    assert!(!fs::read_to_string(yard.path("told")).unwrap().contains("yes"));
}
