//! The state of a working tree.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failing step of a test is a failing test")]

mod common;

use asya_for_git_git::{Compared, DiffOptions, Repository, Source, Wanted};
use asya_for_git_model::{Change, ChangeKind, Conflict, ConflictSide, FailureKind, Head, OperationKind, Revision, Tracking};
use common::{Boat, Harbour, path};

async fn changes(repository: &Repository) -> Vec<Change> {
    repository.status(1000).await.unwrap().status.changes
}

/// `main` and `side` both changed `a`, and `side` deleted `gone`, which `main` changed.
fn parted(harbour: &Harbour, name: &str) -> Boat {
    let boat = harbour.init(name, &[]);
    boat.write("a", "1\n2\n3\n");
    boat.write("gone", "x\n");
    boat.commit("Base");
    boat.git(&["checkout", "-q", "-b", "side"]);
    boat.write("a", "1\nside\n3\n");
    boat.git(&["rm", "-q", "gone"]);
    boat.commit("Side");
    boat.git(&["checkout", "-q", "main"]);
    boat.write("a", "1\nmain\n3\n");
    boat.write("gone", "y\n");
    boat.commit("Main");
    boat
}

#[tokio::test]
async fn an_empty_repository() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    let repository = harbour.open(&boat).await;
    let read = repository.status(1000).await.unwrap();
    assert!(read.status.is_clean() && read.status.operation.is_none() && read.status.upstream.is_none());
    assert!(matches!(&read.status.head, Head::Unborn(name) if name.to_string() == "main"));
    boat.write("first", "x");
    assert_eq!(changes(&repository).await[0].tracking, Tracking::Untracked);
}

#[tokio::test]
async fn files_of_every_kind() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    for name in ["changed", "deleted", "old name", "staged", "untracked again"] {
        boat.write(name, format!("{name}\nlong enough to be known again\n"));
    }
    boat.commit("One");
    boat.write("changed", "new");
    std::fs::remove_file(boat.root.join("deleted")).unwrap();
    boat.git(&["mv", "old name", "new name"]);
    boat.write("staged", "x");
    boat.git(&["add", "staged"]);
    boat.git(&["rm", "-q", "--cached", "untracked again"]);
    boat.write("folder/\u{65e5}\u{672c}", "x");
    boat.write("-option", "x");

    let read: Vec<_> = changes(&harbour.open(&boat).await)
        .await
        .into_iter()
        .map(|change| (change.path.to_string(), change.kind, change.staged, change.tracking == Tracking::Tracked))
        .collect();
    let wanted = [
        ("-option", ChangeKind::Added, false, false),
        ("changed", ChangeKind::Modified, false, true),
        ("deleted", ChangeKind::Deleted, false, true),
        ("folder/\u{65e5}\u{672c}", ChangeKind::Added, false, false),
        ("new name", ChangeKind::Renamed, true, true),
        ("staged", ChangeKind::Modified, true, true),
        ("untracked again", ChangeKind::Modified, true, true),
    ];
    assert_eq!(read, wanted.map(|(name, kind, staged, tracked)| (name.to_owned(), kind, staged, tracked)));
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn names_that_are_no_text_and_differ_only_in_capitals() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt as _};
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    for name in [&b"line\nbreak"[..], b"\xff\xfe", b"Same", b"same"] {
        std::fs::write(boat.root.join(OsStr::from_bytes(name)), "x").unwrap();
    }
    let read: Vec<_> = changes(&harbour.open(&boat).await).await.into_iter().map(|change| change.path.as_bytes().to_vec()).collect();
    assert_eq!(read, [&b"Same"[..], b"line\nbreak", b"same", b"\xff\xfe"]);
}

#[tokio::test]
async fn a_long_list_is_cut() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    for number in 0..20 {
        boat.write(&format!("{number:02}"), "x");
    }
    let status = harbour.open(&boat).await.status(5).await.unwrap().status;
    assert_eq!((status.changes.len(), status.cut_off), (5, Some(20)));
}

#[tokio::test]
async fn what_the_branch_follows() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.commit("One");
    harbour.boat(".").git(&["clone", "-q", "a", "b"]);
    let clone = harbour.boat("b");
    clone.commit("Here");
    boat.commit("There");
    clone.git(&["fetch", "-q"]);
    let repository = harbour.open(&clone).await;
    let upstream = repository.status(10).await.unwrap().status.upstream.unwrap();
    assert_eq!((upstream.remote.to_string(), upstream.branch.to_string()), ("origin".to_owned(), "main".to_owned()));
    assert_eq!((upstream.exists, upstream.ahead, upstream.behind), (true, 1, 1));
    clone.git(&["update-ref", "-d", "refs/remotes/origin/main"]);
    assert!(!repository.status(10).await.unwrap().status.upstream.unwrap().exists);
}

#[tokio::test]
async fn a_merge_that_stopped() {
    let harbour = Harbour::new();
    let boat = parted(&harbour, "a");
    assert!(!boat.try_git(&["merge", "side"]).status.success());
    let repository = harbour.open(&boat).await;
    let status = repository.status(1000).await.unwrap().status;
    let operation = status.operation.clone().unwrap();
    assert_eq!((operation.kind, operation.other), (OperationKind::Merge, Some(boat.id("side"))));
    assert_eq!((operation.branch.unwrap().to_string(), operation.before), ("main".to_owned(), Some(boat.id("main"))));
    let conflicts: Vec<_> = status.conflicts().map(|change| (change.path.clone(), change.conflict.unwrap())).collect();
    assert_eq!(
        conflicts,
        [
            (path("a"), Conflict { ours: ConflictSide::Modified, theirs: ConflictSide::Modified, marks: Some(1) }),
            (path("gone"), Conflict { ours: ConflictSide::Modified, theirs: ConflictSide::Deleted, marks: None }),
        ]
    );
    boat.write("a", "1\nboth\n3\n");
    let solved = changes(&repository).await;
    assert_eq!(solved[0].conflict.unwrap().marks, Some(0));
}

#[tokio::test]
async fn longer_marks_are_counted_as_the_attributes_say() {
    let harbour = Harbour::new();
    let boat = parted(&harbour, "a");
    boat.write(".git/info/attributes", "a conflict-marker-size=12\n");
    boat.try_git(&["merge", "side"]);
    let changes = changes(&harbour.open(&boat).await).await;
    assert_eq!(changes[0].conflict.unwrap().marks, Some(1));
}

#[tokio::test]
async fn every_operation_that_can_stop() {
    let harbour = Harbour::new();
    for (name, command, kind) in [
        ("pick", vec!["cherry-pick", "side"], OperationKind::CherryPick),
        ("revert", vec!["revert", "--no-edit", "HEAD~1"], OperationKind::Revert),
        ("rebase", vec!["rebase", "side"], OperationKind::Rebase),
        ("apply", vec!["rebase", "--apply", "side"], OperationKind::Rebase),
        ("squash", vec!["merge", "--squash", "side"], OperationKind::Squash),
        ("bisect", vec!["bisect", "start", "HEAD", "HEAD~1"], OperationKind::Bisect),
    ] {
        let boat = parted(&harbour, name);
        let main = boat.id("main");
        boat.try_git(&command);
        let status = harbour.open(&boat).await.status(1000).await.unwrap().status;
        let operation = status.operation.unwrap_or_else(|| panic!("{name}"));
        assert_eq!(operation.kind, kind, "{name}");
        assert_eq!(operation.branch.unwrap().to_string(), "main", "{name}");
        if kind == OperationKind::Rebase {
            assert_eq!((operation.before, operation.step), (Some(main), Some((1, 1))), "{name}");
            assert!(matches!(status.head, Head::Detached(_)));
        }
    }
}

#[tokio::test]
async fn a_submodule_with_changes() {
    let harbour = Harbour::new();
    let inner = harbour.init("inner", &[]);
    inner.commit("One");
    let boat = harbour.init("a", &[]);
    boat.git(&["submodule", "--quiet", "add", "../inner", "sub"]);
    boat.commit("One");
    boat.write("sub/new", "x");
    let change = changes(&harbour.open(&boat).await).await.remove(0);
    let state = change.submodule.unwrap();
    assert!(state.untracked && !state.commit && !state.changes);
}

/// A look from the app must never be in the way of a program in the terminal.
#[tokio::test]
async fn reading_takes_no_lock() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "x");
    boat.commit("One");
    boat.write("a", "y");
    boat.write(".git/index.lock", "");
    let before = std::fs::read(boat.git_dir().join("index")).unwrap();
    assert_eq!(changes(&harbour.open(&boat).await).await.len(), 1);
    assert_eq!(std::fs::read(boat.git_dir().join("index")).unwrap(), before);
}

/// After a power cut the file of a branch can be empty. Such a repository is not an empty one.
#[tokio::test]
async fn a_damaged_branch_is_not_a_new_one() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "x");
    boat.commit("One");
    for damaged in [String::new(), "\0".repeat(41), "nonsense\n".to_owned()] {
        boat.write(".git/refs/heads/main", &damaged);
        let repository = harbour.open(&boat).await;
        assert_eq!(repository.status(10).await.unwrap_err().kind, FailureKind::BranchDamaged, "{damaged:?}");
        assert_eq!(repository.log(&Revision::Head, 0, 10).await.unwrap_err().kind, FailureKind::BranchDamaged, "{damaged:?}");
        assert_eq!(repository.files(&Compared::WorkingTree).await.unwrap_err().kind, FailureKind::BranchDamaged, "{damaged:?}");
    }
}

/// Looking at a clone without contents reaches no other computer; what is not there is told.
#[tokio::test]
async fn a_partial_clone_is_read_without_fetching() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.git(&["config", "uploadpack.allowFilter", "true"]);
    boat.write("a", "1\n2\n3\n4\n");
    boat.commit("One");
    boat.write("a", "1\n2\n3\nfour\n");
    boat.commit("Two");
    let address = format!("file://{}", boat.root.display().to_string().replace('\\', "/"));
    harbour.boat(".").git(&["clone", "-q", "--filter=blob:none", &address, "b"]);
    let clone = harbour.boat("b");
    clone.git(&["mv", "a", "b"]);
    clone.write("b", "1\n2\n3\nfour\n5\n");
    clone.git(&["add", "b"]);
    let repository = harbour.open(&clone).await;
    assert!(repository.layout().partial);
    assert_eq!(changes(&repository).await.len(), 1);

    let old = Source::At(Revision::Parent(clone.id("HEAD"), 1));
    let missing = repository.file(&old, &path("a"), 100).await.unwrap_err();
    assert_eq!(missing.kind, FailureKind::ContentMissing);
    assert_eq!(repository.file(&old, &path("none"), 100).await.unwrap(), None);
    let files = repository.files(&Compared::Commit(clone.id("HEAD"))).await.unwrap();
    assert_eq!((files.len(), files[0].kind, files[0].lines), (1, ChangeKind::Modified, None));
    let diff = repository.diff(&Compared::Commit(clone.id("HEAD")), &Wanted::from(&files[0]), &DiffOptions::default()).await.unwrap_err();
    assert_eq!(diff.kind, FailureKind::ContentMissing);
}
