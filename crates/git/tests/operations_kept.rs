//! What an operation keeps: what it is, and files that are saved from it.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failing step of a test is a failing test")]

mod common;

use std::fs;

use asya_for_git_git::{
    Checkout, Control, Delete, Gone, Joined, KeptFile, KeptFrom, KeptKind, KeptWork, Leaving, MergeKind, Removed, Repository, ResetKind,
    Side, UndoState,
};
use asya_for_git_model::FailureKind;
use common::{Boat, Harbour, branch, changes, commit, contents, exists, kind, path, trash};

fn files(kept: &KeptWork) -> Vec<(String, KeptFrom, KeptKind, Option<u64>)> {
    kept.files.iter().map(|file| (file.path.to_string(), file.of, file.kind, file.size)).collect()
}

fn summaries(kept: &KeptWork) -> Vec<&str> {
    kept.commits.iter().map(|commit| commit.summary.as_str()).collect()
}

fn file(name: &str, of: KeptFrom, size: u64) -> (String, KeptFrom, KeptKind, Option<u64>) {
    (name.into(), of, KeptKind::File, Some(size))
}

/// A stash of all that is open, dropped again.
async fn dropped(boat: &Boat, repository: &Repository) -> (u64, KeptWork) {
    boat.git(&["stash", "push", "-q", "--include-untracked"]);
    let number = repository.drop_stash(&boat.id("stash@{0}"), &Control::default()).await.unwrap();
    (number, repository.kept(number).await.unwrap())
}

fn named<'k>(kept: &'k KeptWork, name: &str) -> &'k KeptFile {
    kept.files.iter().find(|file| file.path == path(name)).unwrap()
}

#[tokio::test]
async fn solutions_are_told_apart_from_what_came_with_the_merge() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    boat.write("other", "1\n");
    boat.commit("One");
    boat.git(&["checkout", "-q", "-b", "side"]);
    boat.write("a", "side\n");
    boat.write("b", "only at the side\n");
    let side = boat.commit("Side");
    boat.git(&["checkout", "-q", "main"]);
    boat.write("a", "main\n");
    boat.commit("Main");
    let repository = harbour.open(&boat).await;
    let control = Control::default();
    let joined = repository.merge(&branch("side").to_ref(), &side, MergeKind::Merge, true, &control).await.unwrap();
    assert!(matches!(joined, Joined::Stopped { .. }), "{joined:?}");

    boat.write("a", "typed\n");
    let solved = repository.solve_with(&path("a"), Side::Theirs, &control).await.unwrap();
    let before_solving = repository.kept(solved).await.unwrap();
    assert_eq!(files(&before_solving), [file("a", KeptFrom::Solving, 6)]);
    assert_eq!((before_solving.commits.len(), before_solving.more_commits, before_solving.more_files), (0, false, false));

    boat.write("a", "the work of an hour\n");
    let given_up = repository.give_up(&control).await.unwrap().unwrap();
    let kept = repository.kept(given_up).await.unwrap();
    assert_eq!(files(&kept), [file("a", KeptFrom::GivingUp, 20)], "what the side has is not lost");
    assert_eq!(summaries(&kept), [""; 0]);
    // The conflict can't come back any more. It is still known what was typed into it.
    let undos = repository.undos().await.unwrap();
    assert!(undos.iter().any(|undo| undo.number == solved && undo.state == UndoState::OnlyKept));
    assert_eq!(repository.kept(solved).await.unwrap(), before_solving);
}

#[tokio::test]
async fn a_reset_keeps_commits_files_and_what_was_staged() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    boat.write("same", "1\n");
    let first = boat.commit("One");
    let repository = harbour.open(&boat).await;
    for (kind, kept_files) in [
        (ResetKind::Soft, vec![]),
        (ResetKind::Mixed, vec![file("a", KeptFrom::Staged, 7)]),
        (ResetKind::Hard, vec![file("a", KeptFrom::PutAway, 5), file("a", KeptFrom::Staged, 7)]),
    ] {
        boat.write("a", "2\n");
        let second = boat.commit("Two");
        boat.write("a", "staged\n");
        boat.git(&["add", "a"]);
        boat.write("a", "work\n");
        let number = repository.reset(&first, &second, kind, &Control::default()).await.unwrap();
        let kept = repository.kept(number).await.unwrap();
        assert_eq!((files(&kept), summaries(&kept)), (kept_files, vec!["Two"]), "{kind:?}");
        boat.git(&["reset", "-q", "--hard"]);
    }
}

#[tokio::test]
async fn commits_of_a_deleted_branch_are_told_up_to_a_limit() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.commit("One");
    boat.git(&["checkout", "-q", "-b", "side"]);
    for number in 1..=51 {
        boat.commit(&format!("Side {number}"));
    }
    let tip = boat.id("HEAD");
    boat.git(&["checkout", "-q", "main"]);
    let repository = harbour.open(&boat).await;
    let delete = Delete { name: branch("side"), not_merged: true, at_remote: None };
    let number = repository.delete_branch(&delete, &Control::default()).await.unwrap();
    let kept = repository.kept(number).await.unwrap();
    assert_eq!((kept.commits.len(), kept.more_commits, kept.files.len()), (50, true, 0));
    assert_eq!((kept.commits[0].summary.as_str(), kept.commits[49].summary.as_str()), ("Side 51", "Side 2"));

    // Where something else leads to them they are not lost.
    boat.git(&["tag", "half", &format!("{tip}~1")]);
    let kept = repository.kept(number).await.unwrap();
    assert_eq!((summaries(&kept), kept.more_commits), (vec!["Side 51"], false));
    let other = harbour.path("other");
    repository.add_worktree(&other, &Checkout::Commit(tip.clone()), &Control::default()).await.unwrap();
    assert_eq!(repository.kept(number).await.unwrap().commits, []);
}

#[tokio::test]
async fn a_repository_without_a_commit_has_kept_work_too() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    let repository = harbour.open(&boat).await;
    let control = Control::default();
    commit(&repository, "One", &["a"]).await.unwrap();
    let number = repository.undo_commit(Some(&branch("main")), &boat.id("HEAD"), &control).await.unwrap();
    let kept = repository.kept(number).await.unwrap();
    assert_eq!((summaries(&kept), kept.files.len()), (vec!["One"], 0));

    boat.git(&["add", "a"]);
    let to_trash = trash(harbour.path("trash"));
    let discarded = repository.discard(&changes(&repository, &["a"]).await, Gone::Trash(&to_trash), &control).await.unwrap();
    let kept = repository.kept(discarded.undo.unwrap()).await.unwrap();
    assert_eq!((files(&kept), kept.commits.len()), (vec![file("a", KeptFrom::Staged, 2)], 0));
}

#[tokio::test]
async fn a_removed_worktree_keeps_its_commits_and_what_was_staged() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    boat.write("same", "1\n");
    boat.commit("One");
    let repository = harbour.open(&boat).await;
    let control = Control::default();
    let folder = harbour.path("other");
    repository.add_worktree(&folder, &Checkout::Commit(boat.id("HEAD")), &control).await.unwrap();
    let other = harbour.boat("other");
    other.write("a", "2\n");
    other.commit("Of no branch");
    other.write("a", "staged\n");
    other.git(&["add", "a"]);
    let to_trash = trash(harbour.path("trash"));
    let told = Leaving { uncommitted: 1, ignored: 0, submodules: false };
    let removed = repository.remove_worktree(&folder, told, Gone::Trash(&to_trash), &control).await.unwrap();
    let Removed::Done(number) = removed else { panic!("{removed:?}") };
    let kept = repository.kept(number).await.unwrap();
    assert_eq!((files(&kept), summaries(&kept)), (vec![file("a", KeptFrom::Worktree, 7)], vec!["Of no branch"]));
}

#[tokio::test]
async fn a_dropped_stash_is_told_with_its_new_files_and_submodules() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    boat.write("gone", "1\n");
    let first = boat.commit("One");
    let repository = harbour.open(&boat).await;
    boat.write("a", "staged\n");
    boat.git(&["add", "a"]);
    boat.write("a", "work\n");
    boat.write("new", "new\n");
    fs::remove_file(boat.root.join("gone")).unwrap();
    let (number, kept) = dropped(&boat, &repository).await;
    let stashed = [file("a", KeptFrom::Stashed, 5), file("new", KeptFrom::Stashed, 4), file("a", KeptFrom::Staged, 7)];
    assert_eq!(files(&kept), stashed);
    assert_eq!(repository.kept(number + 1).await.unwrap_err().kind, FailureKind::ChangedMeanwhile);

    let second = boat.commit("Two");
    boat.git(&["update-index", "--add", "--cacheinfo", &format!("160000,{first},sub")]);
    let number = repository.reset(&first, &second, ResetKind::Mixed, &Control::default()).await.unwrap();
    let kept = repository.kept(number).await.unwrap();
    assert_eq!(files(&kept), [("sub".into(), KeptFrom::Staged, KeptKind::Submodule, None)]);
    let to = harbour.path("copy");
    let refused = repository.save_kept(number, &kept.files[0], &to).await.unwrap_err();
    assert!(refused.details.contains("submodule") && refused.details.contains(first.as_str()), "{refused:?}");
    assert!(!exists(&to));
}

/// Any commit can be brought into the list of stashes by hand.
#[tokio::test]
async fn a_stash_that_is_none_hides_nothing() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    let first = boat.commit("One");
    boat.write("b", "22\n");
    let second = boat.commit("Two");
    for (number, stash) in [(1, &first), (2, &second)] {
        let record = format!("asya-for-git: something that can be taken back\n\ntakes drop-stash\nfinished\nworktree -\nstash {stash} -\n");
        let record = boat.git(&["commit-tree", "HEAD^{tree}", "-p", stash.as_str(), "-m", &record]);
        boat.git(&["update-ref", &format!("refs/asya-for-git/undo/{number}"), &record]);
    }
    let repository = harbour.open(&boat).await;
    assert_eq!(files(&repository.kept(1).await.unwrap()), [file("a", KeptFrom::Stashed, 2)]);
    assert_eq!(files(&repository.kept(2).await.unwrap()), [file("b", KeptFrom::Stashed, 3)]);
}

#[tokio::test]
async fn a_saved_file_is_what_a_checkout_writes_and_writes_over_nothing() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write(".gitattributes", "*.txt text eol=crlf\n");
    boat.write("a.txt", "1\r\n");
    boat.commit("One");
    let repository = harbour.open(&boat).await;
    let large = vec![b'x'; 20 << 20];
    boat.write("a.txt", "1\r\n2\r\n");
    boat.write("large", &large);
    let (number, kept) = dropped(&boat, &repository).await;
    let folder = harbour.path("copies");
    fs::create_dir(&folder).unwrap();
    let text = folder.join("a (kept).txt");
    assert_eq!(named(&kept, "a.txt").size, Some(4), "in the repository it has other line ends");
    repository.save_kept(number, named(&kept, "a.txt"), &text).await.unwrap();
    assert_eq!(fs::read(&text).unwrap(), b"1\r\n2\r\n");
    repository.save_kept(number, named(&kept, "large"), &folder.join("large")).await.unwrap();
    assert_eq!(fs::read(folder.join("large")).unwrap(), large);

    fs::write(&text, "mine").unwrap();
    let taken = FailureKind::Exists("a (kept).txt".into());
    assert_eq!(kind(repository.save_kept(number, named(&kept, "a.txt"), &text).await), taken);
    assert_eq!(fs::read(&text).unwrap(), b"mine");
    assert!(repository.save_kept(number, named(&kept, "a.txt"), "relative".as_ref()).await.is_err());
    assert!(repository.save_kept(number, named(&kept, "a.txt"), &folder.join("nowhere/a")).await.is_err());
    repository.forget(number).await.unwrap();
    let late = repository.save_kept(number, named(&kept, "a.txt"), &folder.join("late")).await;
    assert_eq!(kind(late), FailureKind::ChangedMeanwhile);
    assert_eq!(contents(&folder).len(), 2, "nothing else is left there");
}

#[tokio::test]
async fn the_note_of_a_large_file_is_not_saved_as_the_file() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.commit("One");
    let repository = harbour.open(&boat).await;
    boat.write("film", format!("version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize 12345\n", "4d".repeat(32)));
    let (number, kept) = dropped(&boat, &repository).await;
    let folder = harbour.path("copies");
    fs::create_dir(&folder).unwrap();
    let missing = repository.save_kept(number, named(&kept, "film"), &folder.join("film")).await;
    assert_eq!(kind(missing), FailureKind::LargeFileMissing(path("film")));
    assert_eq!(contents(&folder).len(), 0);
}

#[cfg(unix)]
mod unix {
    use std::{
        os::unix::fs::{PermissionsExt as _, symlink},
        time::Duration,
    };

    use super::*;

    #[tokio::test]
    async fn programs_and_links_stay_what_they_are() {
        let harbour = Harbour::new();
        let boat = harbour.init("a", &[]);
        boat.commit("One");
        let repository = harbour.open(&boat).await;
        boat.write("run", "#!/bin/sh\n");
        fs::set_permissions(boat.root.join("run"), fs::Permissions::from_mode(0o755)).unwrap();
        boat.write("plain", "plain\n");
        symlink("../no where", boat.root.join("link")).unwrap();
        let (number, kept) = dropped(&boat, &repository).await;
        let kinds: Vec<_> = kept.files.iter().map(|file| (file.path.to_string(), file.kind)).collect();
        let expected = [("link", KeptKind::Link), ("plain", KeptKind::File), ("run", KeptKind::Executable)];
        assert_eq!(kinds, expected.map(|(name, kind)| (name.to_owned(), kind)));

        let folder = harbour.path("copies");
        fs::create_dir(&folder).unwrap();
        for file in &kept.files {
            repository.save_kept(number, file, &folder.join(file.path.to_string())).await.unwrap();
        }
        assert_eq!(fs::read_link(folder.join("link")).unwrap(), std::path::Path::new("../no where"));
        let mode = |name: &str| folder.join(name).metadata().unwrap().permissions().mode();
        assert_eq!((mode("run") & 0o100, mode("plain") & 0o111), (0o100, 0));
        let new = harbour.path("new");
        fs::write(&new, "").unwrap();
        assert_eq!(mode("plain"), new.metadata().unwrap().permissions().mode(), "as any new file");

        // A link that leads nowhere is something too, and nobody writes through it.
        for file in &kept.files {
            assert_eq!(kind(repository.save_kept(number, file, &folder.join("link")).await), FailureKind::Exists("link".into()));
        }
        assert!(!exists(&harbour.path("no where")));
    }

    /// A repository with a filter for everything, and a file `a` that is kept.
    async fn filtered(harbour: &Harbour, smudge: &str, is_required: bool) -> (Repository, u64, KeptFile) {
        let boat = harbour.init("a", &[]);
        boat.commit("One");
        boat.git(&["config", "filter.own.smudge", smudge]);
        boat.git(&["config", "filter.own.required", if is_required { "true" } else { "false" }]);
        boat.git(&["config", "filter.own.clean", "cat"]);
        let repository = harbour.open(&boat).await;
        boat.write("a", "content\n");
        let (number, kept) = dropped(&boat, &repository).await;
        boat.write(".gitattributes", "a filter=own\n");
        (repository, number, named(&kept, "a").clone())
    }

    #[tokio::test]
    async fn a_filter_is_told_to_fetch_nothing_and_its_failure_leaves_nothing() {
        let harbour = Harbour::new();
        let (repository, number, file) = filtered(&harbour, "test \"$GIT_LFS_SKIP_SMUDGE\" = 1 && tr a-z A-Z", true).await;
        let to = harbour.path("saved");
        repository.save_kept(number, &file, &to).await.unwrap();
        assert_eq!(fs::read(&to).unwrap(), b"CONTENT\n");

        // Git itself would take the content without a filter that is not required.
        for is_required in [true, false] {
            let harbour = Harbour::new();
            let (repository, number, file) = filtered(&harbour, "echo half; false", is_required).await;
            let folder = harbour.path("copies");
            fs::create_dir(&folder).unwrap();
            let failure = repository.save_kept(number, &file, &folder.join("a")).await.unwrap_err();
            assert!(failure.details.contains("external filter"), "{failure:?}");
            assert_eq!(contents(&folder).len(), 0);
        }
    }

    #[tokio::test]
    async fn one_that_is_stopped_leaves_nothing() {
        let harbour = Harbour::new();
        let (repository, number, file) = filtered(&harbour, "echo half; exec sleep 60", true).await;
        let folder = harbour.path("copies");
        fs::create_dir(&folder).unwrap();
        let to = folder.join("a");
        let begun = async {
            while contents(&folder).is_empty() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        tokio::select! {
            saved = repository.save_kept(number, &file, &to) => panic!("{saved:?}"),
            () = begun => {}
        }
        assert_eq!(contents(&folder).len(), 0);
    }

    #[tokio::test]
    async fn a_folder_nobody_may_write_in_is_named() {
        let harbour = Harbour::new();
        let (repository, number, file) = filtered(&harbour, "cat", true).await;
        let folder = harbour.path("copies");
        fs::create_dir(&folder).unwrap();
        // Root may write everywhere.
        let Some(_shut) = common::shut(&folder) else { return };
        assert_eq!(kind(repository.save_kept(number, &file, &folder.join("a")).await), FailureKind::AccessDenied(folder.clone()));
    }
}
