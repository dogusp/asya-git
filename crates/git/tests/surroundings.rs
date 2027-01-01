//! What is ignored, and folders of somebody else, asked of the real git.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failing step of a test is a failing test")]

mod common;

use std::{fs, path::Path};

use asya_for_git_model::Revision;
use common::{Harbour, path};

#[tokio::test]
async fn what_git_ignores_is_known() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write(".gitignore", "target/\n*.log\nkept/\n");
    boat.write("kept/followed", "x");
    boat.git(&["add", "-f", "kept/followed"]);
    boat.commit("One");
    for name in ["target/debug/x", "src/a.log", "src/new", "only/b.log", "kept/other"] {
        boat.write(name, "x");
    }
    let repository = harbour.open(&boat).await;
    let found = repository.ignored_paths().await.unwrap();
    assert!(!found.is_cut_off());
    for folder in ["target", "target/debug"] {
        assert!(found.has(&path(folder), true), "{folder}");
    }
    // `kept` has a file that git follows, and into `only` something else may still come.
    for folder in ["src", "only", "kept"] {
        assert!(!found.has(&path(folder), true), "{folder}");
    }
    assert!(found.has(&path("src/a.log"), false) && !found.has(&path("src/new"), false) && !found.has(&path("kept/followed"), false));
    assert!(found.has_same_folders(&repository.ignored_paths().await.unwrap()));
}

/// Pushed to another branch than the one that is followed, it is still at the remote.
#[tokio::test]
async fn a_commit_on_any_branch_of_a_remote_is_there() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    for name in ["One", "Two", "Three"] {
        boat.write("a", name);
        boat.commit(name);
    }
    let repository = harbour.open(&boat).await;
    let ids = async |from: Revision, count| repository.on_no_remote(&from, count).await.unwrap();
    let all = repository.history(&Revision::Head, 9).await.unwrap();
    assert_eq!((all.len(), ids(Revision::Head, 9).await), (3, all.clone()));
    assert_eq!(ids(Revision::Head, 2).await, all[..2]);
    boat.git(&["update-ref", "refs/remotes/origin/other", "HEAD~1"]);
    assert_eq!(ids(Revision::Head, 9).await, all[..1]);
    assert_eq!(ids(Revision::Object(all[1].clone()), 9).await, []);
}

#[tokio::test]
async fn one_folder_is_trusted_beside_the_others() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.git(&["config", "--global", "safe.directory", "/before"]);
    let git = harbour.git().await;
    for _ in 0..2 {
        git.trust_folder(&harbour.path("it's [a] b")).await.unwrap();
    }
    let named = harbour.path("it's [a] b");
    assert_eq!(boat.git(&["config", "--global", "--get-all", "safe.directory"]), format!("/before\n{}", named.display()));
    let before = fs::read(harbour.path("config")).unwrap();
    for all in [Path::new("*"), &harbour.path("*")] {
        assert!(git.trust_folder(all).await.is_err());
    }
    assert_eq!(fs::read(harbour.path("config")).unwrap(), before);
}
