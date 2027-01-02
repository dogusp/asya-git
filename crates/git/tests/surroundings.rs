//! What is ignored, and folders of somebody else, asked of the real git.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failing step of a test is a failing test")]

mod common;

use std::{fs, path::Path};

use asya_for_git_model::{RemoteName, Revision};
use common::{Harbour, branch, path};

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

/// `side` was never pushed. A tag on it would publish its commits, so it does not belong to a push of `main`.
#[tokio::test]
async fn tags_are_told_by_the_branch_that_has_them_and_the_commits_they_bring() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.commit("One");
    boat.git(&["tag", "old"]);
    boat.commit("Two");
    boat.git(&["tag", "-a", "-m", "Two", "v2"]);
    boat.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    boat.git(&["checkout", "-q", "-b", "side"]);
    boat.commit("Three");
    boat.commit("Four");
    boat.git(&["tag", "-a", "-m", "Four", "private"]);
    boat.git(&["tag", "at-a-file", &boat.git(&["hash-object", "-w", "--stdin"])]);
    let repository = harbour.open(&boat).await;
    let tags = async |name| repository.tags_in(&boat.id(name)).await.unwrap().iter().map(ToString::to_string).collect::<Vec<_>>();
    assert_eq!(tags("main").await, ["old", "v2"]);
    assert_eq!(tags("side").await, ["old", "private", "v2"]);
    assert_eq!(repository.tip_of(&branch("side")).await.unwrap(), Some(boat.id("side")));
    assert_eq!(repository.tip_of(&branch("gone")).await.unwrap(), None);

    let count = async |names: &[&str]| {
        let ids: Vec<_> = names.iter().map(|name| boat.id(name)).collect();
        repository.count_beyond(&RemoteName::origin(), &ids).await.unwrap()
    };
    assert_eq!((count(&[]).await, count(&["old", "v2"]).await), (0, 0));
    assert_eq!((count(&["private"]).await, count(&["v2", "private", "side~1"]).await), (2, 2));
}

/// A company's own remote beside the public one: what the first has is no secret there, but it is one at the second.
#[tokio::test]
async fn what_another_remote_has_is_not_at_this_one() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    for remote in ["origin", "private", "origin/x", "origin2"] {
        boat.git(&["config", &format!("remote.{remote}.url"), "../nowhere"]);
    }
    boat.commit("One");
    boat.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    boat.commit("Two");
    boat.git(&["update-ref", "refs/remotes/origin/deep/er", "HEAD"]);
    boat.commit("Three");
    boat.git(&["update-ref", "refs/remotes/origin2/main", "HEAD"]);
    boat.commit("Four");
    boat.git(&["update-ref", "refs/remotes/origin/x/main", "HEAD"]);
    boat.commit("Five");
    boat.git(&["update-ref", "refs/remotes/private/secret", "HEAD"]);
    let repository = harbour.open(&boat).await;
    let count = async |remote: &str| repository.count_beyond(&RemoteName::new(remote).unwrap(), &[boat.id("HEAD")]).await.unwrap();
    assert_eq!((count("private").await, count("origin").await), (0, 3));
    assert_eq!((count("origin/x").await, count("origin2").await, count("new").await), (1, 2, 5));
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
