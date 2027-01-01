//! Git LFS itself, from the first file to a clone. A folder is the server: Git LFS brings a program of its own for that.

#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::panic, reason = "a failing step of a test is a failing test")]

mod common;

use std::fs;

use asya_for_git_git::{CloneRequest, Control, Ignored, Push};
use asya_for_git_model::{FailureKind, RemoteAddress, RemoteName};
use common::{Boat, Harbour, branch, commit, contents, kind, path, read, status};

const NOTE: &str = "version https://git-lfs.github.com/spec/v1\n";

fn folders() -> Control {
    Control { folders: true, ..Control::default() }
}

fn film(byte: u8) -> Vec<u8> {
    vec![byte; 3 << 20]
}

fn push() -> Push {
    Push {
        remote: RemoteName::new("origin").unwrap(),
        branch: Some((branch("main"), branch("main"))),
        follow: true,
        tags: Vec::new(),
        force: None,
        hooks: true,
    }
}

/// A repository whose films Git LFS keeps, with one of them at the server too.
async fn fleet(harbour: &Harbour) -> Boat {
    harbour.init("server", &["--bare"]);
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    boat.commit("One");
    boat.git(&["remote", "add", "origin", harbour.path("server").to_str().unwrap()]);
    let repository = harbour.open(&boat).await;
    repository.track_large_files(&Ignored::Ending("film".into()), &Control::default()).await.unwrap();
    assert!(repository.programs_with_lfs().await.unwrap().is_some(), "there is nothing but what Git LFS brought");
    let repository = harbour.open(&boat).await;
    boat.write("a b.film", film(1));
    commit(&repository, "Film", &["a b.film", ".gitattributes"]).await.unwrap();
    assert!(boat.git(&["cat-file", "blob", "HEAD:a b.film"]).starts_with(NOTE));
    assert_eq!(status(&repository).await.changes, []);
    repository.push(&push(), &folders()).await.unwrap();
    assert_eq!(contents(&harbour.path("server/lfs/objects")), [film(1)]);
    boat
}

#[tokio::test]
async fn a_clone_has_the_large_files() {
    let harbour = Harbour::new();
    let boat = fleet(&harbour).await;
    // What the user's own `git lfs install` does.
    boat.git(&["lfs", "install", "--skip-repo"]);
    let request = CloneRequest {
        address: RemoteAddress::parse(harbour.path("server").to_str().unwrap()).unwrap(),
        folder: harbour.path("clone"),
        branch: None,
        submodules: true,
    };
    harbour.git().await.clone_repository(&request, &folders()).await.unwrap();
    let clone = harbour.boat("clone");
    assert_eq!(fs::read(clone.root.join("a b.film")).unwrap(), film(1));
    assert_eq!(status(&harbour.open(&clone).await).await.changes, []);
}

#[tokio::test]
async fn large_files_that_are_not_here_are_fetched_on_a_wish() {
    let harbour = Harbour::new();
    let boat = fleet(&harbour).await;
    // Without Git LFS in the user's configuration only its notes come.
    boat.git(&["clone", "-q", harbour.path("server").to_str().unwrap(), harbour.path("clone").to_str().unwrap()]);
    let clone = harbour.boat("clone");
    assert!(read(&clone, "a b.film").starts_with(NOTE));
    clone.git(&["lfs", "install", "--local"]);
    let repository = harbour.open(&clone).await;
    repository.pull_large_files(&folders()).await.unwrap();
    assert_eq!(fs::read(clone.root.join("a b.film")).unwrap(), film(1));
    assert_eq!(status(&repository).await.changes, []);
}

#[tokio::test]
async fn a_kept_large_file_is_saved_whole_or_told() {
    let harbour = Harbour::new();
    let boat = fleet(&harbour).await;
    let repository = harbour.open(&boat).await;
    boat.write("a b.film", film(2));
    boat.git(&["stash", "push", "-q"]);
    let number = repository.drop_stash(&boat.id("stash@{0}"), &Control::default()).await.unwrap();
    let kept = repository.kept(number).await.unwrap();
    let file = kept.files.iter().find(|file| file.path == path("a b.film")).unwrap();
    let folder = harbour.path("copies");
    fs::create_dir(&folder).unwrap();
    repository.save_kept(number, file, &folder.join("film")).await.unwrap();
    assert_eq!(fs::read(folder.join("film")).unwrap(), film(2));
    boat.git(&["config", "lfs.fetchexclude", "*"]);
    repository.save_kept(number, file, &folder.join("not fetched")).await.unwrap();
    assert_eq!(fs::read(folder.join("not fetched")).unwrap(), film(2));

    // It never was at the server, and here it is gone too.
    fs::remove_dir_all(boat.git_dir().join("lfs/objects")).unwrap();
    let missing = repository.save_kept(number, file, &folder.join("again")).await;
    assert_eq!(kind(missing), FailureKind::LargeFileMissing(path("a b.film")));
    assert_eq!(contents(&folder), [film(2), film(2)], "nothing else is left there");
}
