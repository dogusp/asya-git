//! Files that Git does not know and that no list of changes names. Nothing but the disk has them, so no operation writes over them, takes them away or puts
//! them into a commit.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failing step of a test is a failing test")]

mod common;

use std::fs;

use asya_for_git_git::{Carry, Control, MergeKind, Repository, ResetKind, Side, Switch};
use asya_for_git_model::{ChangeKind, FailureKind, ObjectId, RefName};
#[cfg(unix)]
use common::exists;
use common::{Boat, Harbour, branch, changes, commit, kind, object, path, read, status};

fn would_overwrite(names: &[&str]) -> FailureKind {
    FailureKind::WouldOverwrite(names.iter().map(|name| path(name)).collect())
}

/// `.env` was committed once. Now it is ignored and out of the index, and it holds something else.
fn once_tracked(boat: &Boat) {
    boat.git(&["rm", "-q", "--cached", ".env"]);
    boat.write(".git/info/exclude", ".env\n");
    boat.write(".env", "secret\n");
}

#[tokio::test]
async fn a_file_taken_out_of_the_index_does_not_go_into_the_commit() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write(".env", "example\n");
    boat.write("a", "1\n");
    boat.commit("One");
    once_tracked(&boat);
    boat.write("a", "2\n");
    let repository = harbour.open(&boat).await;
    assert_eq!(changes(&repository, &[".env"]).await[0].kind, ChangeKind::Deleted);
    commit(&repository, "Without it", &[".env", "a"]).await.unwrap();
    assert_eq!(boat.git(&["ls-tree", "--name-only", "HEAD"]), "a");
    assert_eq!((status(&repository).await.changes, read(&boat, ".env").as_str()), (Vec::new(), "secret\n"));
}

#[tokio::test]
async fn nor_into_the_commit_of_a_merge() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write(".env", "example\n");
    boat.write("a", "1\n");
    boat.commit("One");
    boat.git(&["branch", "side"]);
    boat.write("a", "main\n");
    boat.commit("Main");
    boat.git(&["checkout", "-q", "side"]);
    boat.write("a", "side\n");
    let tip = boat.commit("Side");
    boat.git(&["checkout", "-q", "main"]);
    let repository = harbour.open(&boat).await;
    let name = RefName::new("refs/heads/side").unwrap();
    repository.merge(&name, &tip, MergeKind::Merge, true, &Control::default()).await.unwrap();
    repository.solve_with(&path("a"), Side::Theirs, &Control::default()).await.unwrap();
    once_tracked(&boat);
    repository.go_on(None, true, &Control::default()).await.unwrap();
    assert_eq!((boat.id("HEAD^2"), boat.git(&["ls-tree", "--name-only", "HEAD"]).as_str()), (tip, "a"));
    assert_eq!(read(&boat, ".env"), "secret\n");
}

#[tokio::test]
async fn a_stash_does_not_come_back_over_one() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    boat.write("gone", "1\n");
    boat.commit("One");
    boat.write("gone", "changed\n");
    boat.write("new", "staged\n");
    boat.git(&["add", "new"]);
    let repository = harbour.open(&boat).await;
    let stash = repository.stash(false, &Control::default()).await.unwrap();
    boat.git(&["rm", "-q", "gone"]);
    boat.commit("Without it");
    boat.write(".git/info/exclude", "new\ngone\n");
    boat.write("new", "mine\n");
    boat.write("gone", "mine too\n");
    assert_eq!(kind(repository.unstash(&stash, &Control::default()).await), would_overwrite(&["gone", "new"]));
    assert_eq!((read(&boat, "new").as_str(), read(&boat, "gone").as_str()), ("mine\n", "mine too\n"));
    assert_eq!(repository.stashes().await.unwrap()[0].commit, stash);
}

#[tokio::test]
async fn nor_does_what_a_reset_put_away() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    let first = boat.commit("One");
    boat.write("a", "2\n");
    let second = boat.commit("Two");
    boat.write("new", "staged\n");
    boat.git(&["add", "new"]);
    let repository = harbour.open(&boat).await;
    let undo = repository.reset(&first, &second, ResetKind::Hard, &Control::default()).await.unwrap();
    boat.write(".git/info/exclude", "new\n");
    boat.write("new", "mine\n");
    assert_eq!(kind(repository.take_back(undo, &Control::default()).await), would_overwrite(&["new"]));
    assert_eq!((boat.id("HEAD"), read(&boat, "new").as_str()), (first, "mine\n"));
    fs::remove_file(boat.root.join("new")).unwrap();
    repository.take_back(undo, &Control::default()).await.unwrap();
    assert_eq!((boat.id("HEAD"), read(&boat, "new").as_str()), (second, "staged\n"));
}

/// `main` deleted `.env`, `side` changed it, and an ignored one stands on the disk.
fn deleted_here_changed_there(harbour: &Harbour) -> (Boat, ObjectId, ObjectId) {
    let boat = harbour.init("a", &[]);
    boat.write(".env", "example\n");
    boat.write("a", "1\n");
    boat.commit("One");
    boat.git(&["branch", "side"]);
    boat.git(&["rm", "-q", ".env"]);
    let main = boat.commit("Without it");
    boat.git(&["checkout", "-q", "side"]);
    boat.write(".env", "changed example\n");
    let side = boat.commit("Side");
    boat.git(&["checkout", "-q", "main"]);
    boat.write(".git/info/exclude", ".env\n");
    boat.write(".env", "secret\n");
    (boat, main, side)
}

#[tokio::test]
async fn a_conflict_is_not_written_over_one() {
    let harbour = Harbour::new();
    let (boat, main, tip) = deleted_here_changed_there(&harbour);
    let repository = harbour.open(&boat).await;
    let ahead = repository.look_ahead(&object(&tip)).await.unwrap();
    assert_eq!(ahead.in_the_way, [path(".env")]);
    let control = Control::default();
    let name = RefName::new("refs/heads/side").unwrap();
    for how in [MergeKind::Merge, MergeKind::Squash] {
        assert_eq!(kind(repository.merge(&name, &tip, how, true, &control).await), would_overwrite(&[".env"]));
    }
    let commits = std::slice::from_ref(&tip);
    assert_eq!(kind(repository.cherry_pick(commits, None, &control).await), would_overwrite(&[".env"]));
    assert_eq!(kind(repository.revert(commits, &control).await), would_overwrite(&[".env"]));
    assert_eq!(kind(repository.rebase(&object(&tip), &control).await), would_overwrite(&[".env"]));
    assert_eq!((boat.id("HEAD"), read(&boat, ".env").as_str()), (main, "secret\n"));
    assert_eq!((status(&repository).await.operation, repository.undos().await.unwrap()), (None, Vec::new()));
}

/// A folder stands where `a` was, with an ignored file and a new one in it.
async fn folder_for_a_file(harbour: &Harbour, ignored: bool) -> (Boat, Repository) {
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    boat.commit("One");
    boat.git(&["branch", "side"]);
    fs::remove_file(boat.root.join("a")).unwrap();
    boat.write(".git/info/exclude", ".env\n");
    boat.write("a/new", "new\n");
    if ignored {
        boat.write("a/.env", "secret\n");
    }
    let repository = harbour.open(&boat).await;
    (boat, repository)
}

#[tokio::test]
async fn one_in_a_folder_that_took_the_place_of_a_file_stays() {
    let harbour = Harbour::new();
    let (boat, repository) = folder_for_a_file(&harbour, true).await;
    let head = boat.id("HEAD");
    let control = Control::default();
    assert_eq!(kind(repository.stash(false, &control).await), would_overwrite(&["a/.env"]));
    let switched = repository.switch(&Switch::Branch(branch("side")), Carry::Stash { replace: false }, &control).await;
    assert_eq!(kind(switched), would_overwrite(&["a/.env"]));
    // A reset keeps no new files, so it names this one too.
    assert_eq!(kind(repository.reset(&head, &head, ResetKind::Hard, &control).await), would_overwrite(&["a/.env", "a/new"]));
    assert_eq!((read(&boat, "a/.env").as_str(), read(&boat, "a/new").as_str()), ("secret\n", "new\n"));
    assert_eq!((repository.stashes().await.unwrap(), repository.undos().await.unwrap()), (Vec::new(), Vec::new()));
}

#[tokio::test]
async fn such_a_folder_comes_back_from_a_stash() {
    let harbour = Harbour::new();
    let (boat, repository) = folder_for_a_file(&harbour, false).await;
    let stash = repository.stash(false, &Control::default()).await.unwrap();
    assert_eq!(read(&boat, "a"), "1\n");
    repository.unstash(&stash, &Control::default()).await.unwrap();
    assert_eq!(read(&boat, "a/new"), "new\n");
    assert_eq!(status(&repository).await.changes.len(), 2);
}

#[tokio::test]
async fn a_file_of_which_only_the_name_was_added_is_named() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    let head = boat.commit("One");
    boat.write("a", "2\n");
    boat.write("noted", "mine\n");
    boat.git(&["add", "--intent-to-add", "noted"]);
    let repository = harbour.open(&boat).await;
    assert_eq!(kind(repository.stash(false, &Control::default()).await), would_overwrite(&["noted"]));
    assert_eq!(kind(repository.reset(&head, &head, ResetKind::Hard, &Control::default()).await), would_overwrite(&["noted"]));
    assert_eq!((read(&boat, "a").as_str(), read(&boat, "noted").as_str()), ("2\n", "mine\n"));
}

#[cfg(unix)]
#[tokio::test]
async fn a_folder_that_became_a_link_is_committed() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("folder/a", "1\n");
    boat.commit("One");
    fs::rename(boat.root.join("folder"), boat.root.join("real")).unwrap();
    std::os::unix::fs::symlink("real", boat.root.join("folder")).unwrap();
    let repository = harbour.open(&boat).await;
    let names: Vec<_> = status(&repository).await.changes.iter().map(|change| change.path.to_string()).collect();
    let undo = commit(&repository, "Two", &names.iter().map(String::as_str).collect::<Vec<_>>()).await.unwrap().undo;
    assert_eq!(boat.git(&["ls-tree", "-r", "--name-only", "HEAD"]), "folder\nreal/a");
    assert_eq!(status(&repository).await.changes, []);
    repository.take_back(undo, &Control::default()).await.unwrap();
    assert!(exists(&boat.root.join("real/a")) && fs::read_link(boat.root.join("folder")).is_ok());
}

/// `main` gave the folder `old` another name. `side` puts a new file into it, and where git would carry that an ignored one stands.
fn renamed_folder(harbour: &Harbour) -> (Boat, ObjectId) {
    let boat = harbour.init("a", &[]);
    boat.write("old/a", "1\n2\n3\n4\n");
    boat.commit("One");
    boat.git(&["checkout", "-q", "-b", "side"]);
    boat.write("old/kept", "theirs\n");
    let side = boat.commit("Side");
    boat.git(&["checkout", "-q", "main"]);
    boat.git(&["mv", "old", "renamed"]);
    boat.commit("Another name");
    boat.write(".git/info/exclude", "renamed/kept\n");
    boat.write("renamed/kept", "mine\n");
    (boat, side)
}

#[tokio::test]
async fn a_folder_with_another_name_leads_nothing_onto_one() {
    for what in ["pick", "rebase", "stash"] {
        let harbour = Harbour::new();
        let (boat, side) = renamed_folder(&harbour);
        // For the rebase a commit of ours puts the file into the folder, and the new ground has the other name.
        if what == "rebase" {
            boat.git(&["branch", "ground"]);
            boat.git(&["checkout", "-q", "side"]);
            boat.write("renamed/kept", "mine\n");
        }
        let repository = harbour.open(&boat).await;
        let control = Control::default();
        match what {
            "pick" => drop(repository.cherry_pick(&[side], None, &control).await.unwrap()),
            "rebase" => drop(repository.rebase(&object(&boat.id("ground")), &control).await.unwrap()),
            _ => {
                boat.git(&["checkout", "-q", "--detach", "side^"]);
                boat.write("old/kept", "theirs\n");
                boat.git(&["add", "old/kept"]);
                let stash = repository.stash(false, &control).await.unwrap();
                boat.git(&["checkout", "-q", "main"]);
                repository.unstash(&stash, &control).await.unwrap();
            }
        }
        assert_eq!((read(&boat, "renamed/kept").as_str(), read(&boat, "old/kept").as_str()), ("mine\n", "theirs\n"), "{what}");
        assert_eq!(status(&repository).await.operation, None, "{what}");
    }
}

#[tokio::test]
async fn a_commit_that_only_deletes_one_is_picked() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write(".env", "example\n");
    boat.write("a", "1\n");
    boat.commit("One");
    boat.git(&["branch", "side"]);
    boat.git(&["rm", "-q", "--cached", ".env"]);
    boat.git(&["commit", "-q", "-m", "Without it"]);
    boat.git(&["checkout", "-q", "--force", "side"]);
    boat.git(&["rm", "-q", ".env"]);
    boat.write("a", "2\n");
    let gone = boat.commit("Without it here too");
    boat.git(&["checkout", "-q", "main"]);
    boat.write(".git/info/exclude", ".env\n");
    boat.write(".env", "secret\n");
    let repository = harbour.open(&boat).await;
    let control = Control::default();
    repository.cherry_pick(&[gone], None, &control).await.unwrap();
    assert_eq!((read(&boat, "a").as_str(), read(&boat, ".env").as_str()), ("2\n", "secret\n"));

    // The way back of a commit that only added it takes it away, and it is not there.
    boat.git(&["checkout", "-q", "--orphan", "other"]);
    boat.git(&["rm", "-q", "-r", "--cached", "."]);
    boat.git(&["add", "a"]);
    boat.git(&["commit", "-q", "-m", "Other"]);
    boat.write("a", "3\n");
    boat.git(&["add", "--force", ".env", "a"]);
    boat.git(&["commit", "-q", "-m", "With it"]);
    let added = boat.id("HEAD");
    boat.git(&["rm", "-q", "--cached", ".env"]);
    boat.git(&["commit", "-q", "-m", "And without"]);
    repository.revert(&[added], &control).await.unwrap();
    assert_eq!((read(&boat, "a").as_str(), read(&boat, ".env").as_str()), ("2\n", "secret\n"));
}

/// `.env` has another name now, and a new one that is ignored stands in its place.
#[tokio::test]
async fn one_under_the_old_name_of_a_renamed_file_goes_along() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write(".env", "example\n");
    boat.write("a", "1\n");
    boat.commit("One");
    boat.git(&["checkout", "-q", "-b", "side"]);
    boat.write("a", "side\n");
    let tip = boat.commit("Side");
    boat.git(&["checkout", "-q", "main"]);
    boat.write("a", "main\n");
    boat.commit("Main");
    boat.write(".git/info/exclude", ".env\n");
    let repository = harbour.open(&boat).await;
    let control = Control::default();
    let rename = |content: &str| {
        boat.git(&["mv", ".env", ".env.example"]);
        boat.write(".env", content);
    };
    rename("secret\n");
    let stash = repository.stash(false, &control).await.unwrap();
    assert_eq!(read(&boat, ".env"), "example\n");
    repository.unstash(&stash, &control).await.unwrap();
    assert_eq!((read(&boat, ".env").as_str(), read(&boat, ".env.example").as_str()), ("secret\n", "example\n"));
    boat.git(&["reset", "-q", "--hard"]);

    for skip in [true, false] {
        repository.cherry_pick(std::slice::from_ref(&tip), None, &control).await.unwrap();
        repository.solve_with(&path("a"), Side::Theirs, &control).await.unwrap();
        let secret = format!("secret {skip}\n");
        rename(&secret);
        if skip {
            repository.skip(&control).await.unwrap();
        } else {
            repository.give_up(&control).await.unwrap();
        }
        assert_eq!((status(&repository).await.operation, read(&boat, ".env").as_str()), (None, "example\n"));
        // Nobody else has it, so it is kept.
        let undos = repository.undos().await.unwrap();
        let held = undos
            .iter()
            .flat_map(|undo| &undo.kept)
            .any(|kept| boat.try_git(&["show", &format!("{kept}:.env")]).stdout == secret.as_bytes());
        assert!(held, "{skip}");
    }
}

/// Git puts changes aside for a merge by itself and brings them back with its folder renames.
#[tokio::test]
async fn a_merge_that_puts_aside_carries_no_new_file_onto_one() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("old/a", "1\n2\n3\n4\n");
    boat.write("b", "1\n");
    boat.commit("One");
    boat.git(&["checkout", "-q", "-b", "side"]);
    boat.git(&["mv", "old", "renamed"]);
    let side = boat.commit("Another name");
    boat.git(&["checkout", "-q", "main"]);
    boat.git(&["config", "merge.autoStash", "true"]);
    boat.write(".git/info/exclude", "renamed/kept\n");
    boat.write("renamed/kept", "mine\n");
    boat.write("b", "2\n");
    boat.write("old/kept", "new\n");
    boat.git(&["add", "old/kept"]);
    let repository = harbour.open(&boat).await;
    let name = RefName::new("refs/heads/side").unwrap();
    let refused = repository.merge(&name, &side, MergeKind::Merge, true, &Control::default()).await;
    assert_eq!(kind(refused), FailureKind::WouldOverwrite(vec![path("old/kept")]));
    assert_eq!((read(&boat, "renamed/kept").as_str(), read(&boat, "old/kept").as_str()), ("mine\n", "new\n"));
    // Without a new file it goes on as the user set it.
    boat.git(&["rm", "-q", "-f", "old/kept"]);
    repository.merge(&name, &side, MergeKind::Merge, true, &Control::default()).await.unwrap();
    assert_eq!((boat.id("HEAD"), read(&boat, "b").as_str(), read(&boat, "renamed/kept").as_str()), (side, "2\n", "mine\n"));
}
