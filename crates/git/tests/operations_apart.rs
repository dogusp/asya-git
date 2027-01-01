//! What is not on the disk although Git knows it: submodules, files that a sparse checkout leaves out, contents that a partial clone left out.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failing step of a test is a failing test")]

mod common;

use std::fs;

use asya_for_git_git::{Carry, Control, Joined, MergeKind, Repository, Side, Solved, Switch, Takes};
use asya_for_git_model::{FailureKind, RefName};
use common::{Boat, Harbour, branch, commit, exists, kind, object, path, read, request, status};

async fn merge_side(repository: &Repository, boat: &Boat) -> Joined {
    let name = RefName::new("refs/heads/side").unwrap();
    repository.merge(&name, &boat.id("side"), MergeKind::Merge, true, &Control::default()).await.unwrap()
}

async fn solve(repository: &Repository, name: &str) {
    repository.solve_with(&path(name), Side::Theirs, &Control::default()).await.unwrap();
}

/// `side` takes a new commit of the submodule `part`, and `a` is changed on both sides. The answer has the new and the old commit of `part`.
fn with_a_part(harbour: &Harbour, here: bool) -> (Boat, String, String) {
    let part = harbour.init("part", &[]);
    part.write("p", "1\n");
    let old = part.commit("One").to_string();
    let boat = harbour.init("a", &[]);
    boat.git(&["submodule", "add", "-q", part.root.to_str().unwrap(), "part"]);
    boat.write("a", "1\n");
    boat.commit("One");
    part.write("p", "2\n");
    let new = part.commit("Two").to_string();
    boat.git(&["checkout", "-q", "-b", "side"]);
    boat.git(&["-C", "part", "pull", "-q"]);
    boat.write("a", "side\n");
    boat.commit("Side");
    boat.git(&["checkout", "-q", "main"]);
    boat.git(&["submodule", "--quiet", "update"]);
    boat.write("a", "main\n");
    boat.commit("Main");
    if !here {
        boat.git(&["submodule", "deinit", "-q", "--all"]);
    }
    (boat, new, old)
}

/// Git would go into it at the end of the switch, and nobody has looked through it.
#[tokio::test]
async fn a_repository_that_lies_where_a_submodule_is_to_come_is_in_the_way() {
    let harbour = Harbour::new();
    let part = harbour.init("part", &[]);
    part.commit("One");
    let boat = harbour.init("a", &[]);
    boat.write("sub/file", "1\n");
    boat.commit("One");
    boat.git(&["checkout", "-q", "-b", "side"]);
    boat.git(&["rm", "-q", "-r", "sub"]);
    boat.git(&["submodule", "add", "-q", "--name", "x", part.root.to_str().unwrap(), "sub"]);
    boat.commit("Side");
    boat.git(&["rm", "-q", "-f", "sub"]);
    boat.git(&["checkout", "-q", "-f", "main"]);
    std::fs::remove_dir_all(boat.git_dir().join("modules")).unwrap();
    boat.git(&["init", "-q", "sub"]);
    let repository = harbour.open(&boat).await;
    let to = Switch::Branch(branch("side"));
    let refused = repository.switch(&to, Carry::Bring, &Control::default()).await.unwrap_err();
    assert_eq!(refused.kind, FailureKind::WouldOverwrite(vec![path("sub")]));
    assert_eq!(read(&boat, "sub/file"), "1\n");
}

/// The folder of a submodule stays when a commit without it is checked out, and it is no stranger when its commit comes back.
#[tokio::test]
async fn a_switch_goes_from_a_submodule_and_back() {
    let harbour = Harbour::new();
    let part = harbour.init("part", &[]);
    part.write("p", "1\n");
    part.commit("One");
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    boat.commit("One");
    boat.git(&["checkout", "-q", "-b", "side"]);
    boat.git(&["submodule", "add", "-q", part.root.to_str().unwrap(), "part"]);
    boat.commit("Side");
    let repository = harbour.open(&boat).await;
    for name in ["main", "side"] {
        repository.switch(&Switch::Branch(branch(name)), Carry::Bring, &Control::default()).await.unwrap();
        assert_eq!(read(&boat, "part/p"), "1\n", "{name}");
    }
}

#[tokio::test]
async fn a_merge_keeps_the_commit_of_a_submodule() {
    for here in [true, false] {
        let harbour = Harbour::new();
        let (boat, new, _) = with_a_part(&harbour, here);
        let repository = harbour.open(&boat).await;
        assert!(matches!(merge_side(&repository, &boat).await, Joined::Stopped { .. }));
        solve(&repository, "a").await;
        repository.go_on(None, true, &Control::default()).await.unwrap();
        assert_eq!((boat.git(&["rev-parse", "HEAD:part"]), read(&boat, "a").as_str()), (new, "side\n"), "{here}");
        assert_eq!(boat.id("HEAD^2"), boat.id("side"));
    }
}

#[tokio::test]
async fn a_rebase_keeps_the_commit_of_a_submodule() {
    for here in [true, false] {
        let harbour = Harbour::new();
        let (boat, new, old) = with_a_part(&harbour, here);
        boat.git(&["checkout", "-q", "side"]);
        let repository = harbour.open(&boat).await;
        // The commit of `side` brings the new commit of `part`, and `part` itself is still at the old one.
        assert!(matches!(repository.rebase(&object(&boat.id("main")), &Control::default()).await.unwrap(), Joined::Stopped { .. }));
        solve(&repository, "a").await;
        repository.go_on(None, true, &Control::default()).await.unwrap();
        assert_eq!((boat.git(&["rev-parse", "HEAD:part"]), boat.git(&["rev-parse", "HEAD^:part"])), (new, old), "{here}");
    }
}

#[tokio::test]
async fn a_submodule_comes_back_into_conflict() {
    for here in [true, false] {
        let harbour = Harbour::new();
        let (boat, theirs, _) = with_a_part(&harbour, true);
        let ours = harbour.boat("a/part").commit("Another").to_string();
        boat.git(&["add", "part"]);
        boat.git(&["commit", "-q", "-m", "Another part"]);
        if !here {
            boat.git(&["submodule", "deinit", "-q", "--force", "--all"]);
        }
        let repository = harbour.open(&boat).await;
        assert!(matches!(merge_side(&repository, &boat).await, Joined::Stopped { .. }));
        let before = boat.git(&["ls-files", "--unmerged"]);
        let out = || boat.git(&["-C", "part", "rev-parse", "HEAD"]);
        let number = repository.solve_with(&path("part"), Side::Theirs, &Control::default()).await.unwrap();
        assert!(!here || out() == theirs);
        repository.take_back(number, &Control::default()).await.unwrap();
        assert_eq!(boat.git(&["ls-files", "--unmerged"]), before, "{here}");
        assert!(!here || out() == ours);
    }
}

#[tokio::test]
async fn a_submodule_that_can_not_change_stays_in_conflict() {
    let harbour = Harbour::new();
    let (boat, _, _) = with_a_part(&harbour, true);
    let ours = harbour.boat("a/part").commit("Another").to_string();
    boat.git(&["add", "part"]);
    boat.git(&["commit", "-q", "-m", "Another part"]);
    let repository = harbour.open(&boat).await;
    assert!(matches!(merge_side(&repository, &boat).await, Joined::Stopped { .. }));
    // The other commit has another content for it.
    boat.write("part/p", "mine\n");
    let before = boat.git(&["ls-files", "--unmerged"]);
    assert!(repository.solve_with(&path("part"), Side::Theirs, &Control::default()).await.is_err());
    assert_eq!(boat.git(&["ls-files", "--unmerged"]), before);
    assert_eq!((read(&boat, "part/p").as_str(), boat.git(&["-C", "part", "rev-parse", "HEAD"])), ("mine\n", ours));
    assert!(repository.undos().await.unwrap().iter().all(|undo| undo.takes != Takes::Solve));
}

#[tokio::test]
async fn a_submodule_in_conflict_that_is_not_here_needs_a_side() {
    let harbour = Harbour::new();
    let (boat, _, old) = with_a_part(&harbour, true);
    // Two commits of `part` that do not follow each other.
    let part = harbour.boat("a/part");
    let third = part.commit("Another").to_string();
    boat.git(&["add", "part"]);
    boat.git(&["commit", "-q", "-m", "Another part"]);
    boat.git(&["submodule", "deinit", "-q", "--force", "--all"]);
    let repository = harbour.open(&boat).await;
    assert!(matches!(merge_side(&repository, &boat).await, Joined::Stopped { .. }));
    let solved = repository.mark_solved(&[path("part")], false, &Control::default()).await.unwrap();
    assert_eq!(solved, Solved { not_here: vec![path("part")], ..Solved::default() });
    // What was solved beside it can be taken back.
    let solved = repository.mark_solved(&[path("a"), path("part")], true, &Control::default()).await.unwrap();
    assert_eq!(solved.not_here, [path("part")]);
    repository.take_back(solved.undo.unwrap(), &Control::default()).await.unwrap();
    assert!(status(&repository).await.conflicts().any(|change| change.path == path("a")));
    assert!(status(&repository).await.conflicts().any(|change| change.path == path("part")));
    repository.solve_with(&path("part"), Side::Ours, &Control::default()).await.unwrap();
    solve(&repository, "a").await;
    repository.go_on(None, true, &Control::default()).await.unwrap();
    assert_eq!(boat.git(&["rev-parse", "HEAD:part"]), third);
    assert_ne!(third, old);
}

/// Everything but the folder `out` is on the disk. Both branches changed `a`, and `side` changed `out/b` and added `out/c`.
fn sparse(harbour: &Harbour) -> Boat {
    let boat = harbour.init("a", &[]);
    for name in ["a", "out/b"] {
        boat.write(name, "1\n");
    }
    boat.commit("One");
    boat.git(&["checkout", "-q", "-b", "side"]);
    for name in ["a", "out/b", "out/c"] {
        boat.write(name, "side\n");
    }
    boat.commit("Side");
    boat.git(&["checkout", "-q", "main"]);
    boat.write("a", "main\n");
    boat.commit("Main");
    boat.git(&["sparse-checkout", "set", "--no-cone", "/*", "!/out/"]);
    assert!(!exists(&boat.root.join("out")));
    boat
}

#[tokio::test]
async fn files_that_are_left_out_come_into_a_merge() {
    let harbour = Harbour::new();
    let boat = sparse(&harbour);
    let repository = harbour.open(&boat).await;
    assert!(matches!(merge_side(&repository, &boat).await, Joined::Stopped { .. }));
    solve(&repository, "a").await;
    repository.go_on(None, true, &Control::default()).await.unwrap();
    for name in ["out/b", "out/c"] {
        assert_eq!(boat.git(&["show", &format!("HEAD:{name}")]), "side");
    }
    assert_eq!((status(&repository).await.changes, exists(&boat.root.join("out"))), (Vec::new(), false));
}

#[tokio::test]
async fn and_into_a_commit_that_is_made_again() {
    let harbour = Harbour::new();
    let boat = sparse(&harbour);
    boat.git(&["checkout", "-q", "side"]);
    let repository = harbour.open(&boat).await;
    let before = boat.git(&["rev-parse", "HEAD^{tree}"]);
    for _ in 0..2 {
        repository.undo_commit(Some(&common::branch("side")), &boat.id("HEAD"), &Control::default()).await.unwrap();
        commit(&repository, "Again", &["a", "out/b", "out/c"]).await.unwrap();
        assert_eq!(boat.git(&["rev-parse", "HEAD^{tree}"]), before);
        // They do not count as deleted afterwards, or the next commit would take them out.
        assert_eq!(status(&repository).await.changes, []);
    }
    assert!(!exists(&boat.root.join("out")));
}

/// `git update-index --skip-worktree`: the user keeps another version on the disk and wants git to leave it alone.
#[tokio::test]
async fn a_file_that_git_was_told_to_leave_alone_stays_in_the_commit() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    boat.commit("One");
    boat.write("a", "2\n");
    let two = boat.commit("Two");
    boat.git(&["update-index", "--skip-worktree", "a"]);
    boat.write("a", "only here\n");
    let repository = harbour.open(&boat).await;
    repository.undo_commit(Some(&common::branch("main")), &two, &Control::default()).await.unwrap();
    commit(&repository, "Again", &["a"]).await.unwrap();
    assert_eq!((boat.git(&["show", "HEAD:a"]), read(&boat, "a").as_str()), ("2".into(), "only here\n"));
    assert_eq!(status(&repository).await.changes, []);
}

#[tokio::test]
async fn a_deleted_file_that_is_back_is_not_deleted() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    boat.write("b", "1\n");
    let head = boat.commit("One");
    let repository = harbour.open(&boat).await;
    fs::remove_file(boat.root.join("a")).unwrap();
    boat.write("b", "2\n");
    let wanted = request(&repository, "Without it", &["a", "b"]).await;
    boat.write("a", "1\n");
    assert_eq!(kind(repository.commit(&wanted, &Control::default()).await), FailureKind::ChangedMeanwhile);
    assert_eq!((boat.id("HEAD"), repository.undos().await.unwrap()), (head, Vec::new()));
    boat.write("a", "back with something else\n");
    repository.commit(&wanted, &Control::default()).await.unwrap();
    assert_eq!(boat.git(&["show", "HEAD:a"]), "back with something else");
}

/// A clone that has only the contents of `main`. Whoever asks the server for more leaves a trace in `seen`, with what it was told.
#[cfg(unix)]
fn partial(harbour: &Harbour, filter: &str) -> (Boat, Boat) {
    let server = harbour.init("server", &[]);
    server.git(&["config", "uploadpack.allowFilter", "true"]);
    server.git(&["config", "uploadpack.allowAnySHA1InWant", "true"]);
    for name in ["a", "b"] {
        server.write(name, format!("{name} of one\n"));
    }
    server.commit("One");
    server.git(&["checkout", "-q", "-b", "side"]);
    server.write("folder/b", "b of side\n");
    server.write("a", "a of side\n");
    server.commit("Side");
    server.git(&["checkout", "-q", "main"]);
    server.write("b", "b of main\n");
    server.commit("Main");
    let address = format!("file://{}", server.root.display());
    server.git(&["clone", "-q", &format!("--filter={filter}"), &address, "../a"]);
    let boat = harbour.boat("a");
    boat.git(&["branch", "side", "origin/side"]);
    let script = harbour.path("upload-pack");
    let text = format!("#!/bin/sh\nenv | grep ASYA_FOR_GIT_ >>'{}'\nexec git upload-pack \"$@\"\n", harbour.path("seen").display());
    fs::write(&script, text).unwrap();
    common::can_run(&script);
    boat.git(&["config", "remote.origin.uploadpack", script.to_str().unwrap()]);
    (boat, server)
}

#[cfg(unix)]
fn with_a_way_to_sign_in() -> Control {
    let asking = asya_for_git_git::Asking {
        helper: "/nowhere/helper".into(),
        address: "address-of-the-app".into(),
        key: "one-time".into(),
        settings: Vec::new(),
    };
    Control { asking: Some(asking), folders: true, ..Control::default() }
}

#[cfg(unix)]
#[tokio::test]
async fn what_a_partial_clone_left_out_is_fetched_with_the_sign_in_first() {
    use asya_for_git_git::{Carry, Checkout, ResetKind, Switch};
    for filter in ["blob:none", "tree:0"] {
        for what in ["switch", "merge", "rebase", "pick", "reset", "worktree"] {
            let harbour = Harbour::new();
            let (boat, _) = partial(&harbour, filter);
            let (main, side) = (boat.id("main"), boat.id("side"));
            let repository = harbour.open(&boat).await;
            let control = with_a_way_to_sign_in();
            let mut place = boat.root.clone();
            match what {
                "switch" => {
                    repository.switch(&Switch::Branch(common::branch("side")), Carry::Bring, &control).await.unwrap();
                }
                "merge" => {
                    let name = RefName::new("refs/heads/side").unwrap();
                    repository.merge(&name, &side, MergeKind::Merge, true, &control).await.unwrap();
                }
                "rebase" => {
                    repository.rebase(&object(&side), &control).await.unwrap();
                }
                "pick" => {
                    repository.cherry_pick(&[side], None, &control).await.unwrap();
                }
                "reset" => {
                    repository.reset(&side, &main, ResetKind::Hard, &control).await.unwrap();
                }
                _ => {
                    place = harbour.path("beside");
                    repository.add_worktree(&place, &Checkout::Commit(side), &control).await.unwrap();
                }
            }
            assert_eq!(fs::read(place.join("folder/b")).unwrap(), b"b of side\n", "{filter} {what}");
            let seen = fs::read_to_string(harbour.path("seen")).unwrap();
            assert!(seen.contains("address-of-the-app"), "{filter} {what}: {seen}");
        }
    }
}

/// For looking at an old version: nothing is checked out, and only what the diff reads comes.
#[cfg(unix)]
#[tokio::test]
async fn the_contents_of_one_file_are_fetched_when_the_user_asks() {
    use asya_for_git_git::{Compared, DiffOptions, Wanted};
    use asya_for_git_model::ChangeKind;
    for filter in ["blob:none", "tree:0"] {
        let harbour = Harbour::new();
        let (boat, _) = partial(&harbour, filter);
        let (main, side) = (boat.id("main"), boat.id("side"));
        let repository = harbour.open(&boat).await;
        let file = Wanted { path: path("folder/b"), from: None, kind: ChangeKind::Added, untracked: false };
        let since = Compared::SinceParted(object(&main), object(&side));
        let options = DiffOptions::default();
        assert!(repository.diff(&since, &file, &options).await.is_err(), "{filter}");
        // The user did not choose this folder as a remote.
        assert!(repository.bring_contents(&since, &file, &Control::default()).await.is_err(), "{filter}");
        repository.bring_contents(&since, &file, &with_a_way_to_sign_in()).await.unwrap();
        assert!(fs::read_to_string(harbour.path("seen")).unwrap().contains("address-of-the-app"), "{filter}");
        for compared in [since, Compared::Commit(side.clone())] {
            assert_eq!(repository.diff(&compared, &file, &options).await.unwrap().len(), 1, "{filter} {compared:?}");
        }
        assert_eq!(boat.git(&["status", "--porcelain"]), "");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn without_a_connection_nothing_begins() {
    use asya_for_git_git::{Carry, ResetKind, Switch};
    let harbour = Harbour::new();
    let (boat, server) = partial(&harbour, "blob:none");
    fs::rename(&server.root, harbour.path("away")).unwrap();
    boat.write("b", "work\n");
    let repository = harbour.open(&boat).await;
    let (control, head) = (with_a_way_to_sign_in(), boat.id("HEAD"));
    let to = Switch::Branch(common::branch("side"));
    repository.switch(&to, Carry::Stash { replace: false }, &control).await.unwrap_err();
    repository.reset(&boat.id("side"), &head, ResetKind::Hard, &control).await.unwrap_err();
    assert_eq!((boat.id("HEAD"), read(&boat, "b").as_str()), (head, "work\n"));
    assert_eq!((repository.stashes().await.unwrap(), repository.undos().await.unwrap()), (Vec::new(), Vec::new()));
}

/// Writes down what the hooks see.
#[cfg(unix)]
fn with_hooks(harbour: &Harbour, boat: &Boat, names: &[&str]) {
    for name in names {
        let text = format!("#!/bin/sh\n{{ echo \"hook ${{0##*/}}\"; env; }} >>'{}'\n", harbour.path("heard").display());
        boat.write(&format!(".git/hooks/{name}"), text);
        common::can_run(&boat.root.join(".git/hooks").join(name));
    }
}

#[cfg(unix)]
#[tokio::test]
async fn no_hook_sees_the_way_to_the_sign_in() {
    use asya_for_git_git::{Carry, Pull, Switch};
    let harbour = Harbour::new();
    let server = harbour.init("server", &[]);
    server.write("a", "1\n");
    server.commit("One");
    server.git(&["clone", "-q", server.root.to_str().unwrap(), "../a"]);
    let boat = harbour.boat("a");
    with_hooks(&harbour, &boat, &["reference-transaction", "pre-auto-gc", "pre-merge-commit"]);
    let repository = harbour.open(&boat).await;
    let heard = || fs::read_to_string(harbour.path("heard")).unwrap_or_default();
    let control = with_a_way_to_sign_in();
    server.write("b", "1\n");
    let two = server.commit("Two");
    let fetched = repository.fetch(None, false, &control).await.unwrap();
    assert!(fetched.iter().all(|one| one.failure.is_none()), "{fetched:?}");
    assert_eq!((boat.id("origin/main"), heard()), (two, String::new()));

    // The join after it runs them as always.
    server.write("c", "1\n");
    server.commit("Three");
    boat.write("mine", "1\n");
    boat.commit("Mine");
    fs::remove_file(harbour.path("heard")).unwrap();
    repository.pull(Some(Pull::Merge), &control).await.unwrap();
    let said = heard();
    assert!(said.lines().any(|line| line == "hook pre-merge-commit"), "{said}");
    assert!(!said.contains("one-time"), "{said}");

    // What a partial clone fetches first is a fetch too.
    let harbour = Harbour::new();
    let (boat, _) = partial(&harbour, "blob:none");
    with_hooks(&harbour, &boat, &["reference-transaction"]);
    let repository = harbour.open(&boat).await;
    repository.switch(&Switch::Branch(common::branch("side")), Carry::Bring, &control).await.unwrap();
    assert!(read(&harbour.boat("."), "seen").contains("one-time"));
    assert!(!fs::read_to_string(harbour.path("heard")).unwrap_or_default().contains("one-time"));
}
