//! One repository: choosing, committing, questions that come back, remotes, stopping, and the end in the middle.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failing step of a test is a failing test")]

mod common;

use std::{fs, time::Duration};

use asya_for_git_core::{
    Ask, Carry, ChangeFilter, Command, CommitOptions, Compared, DiffLook, DiffRow, DiffView, DiffWish, HistoryOf, Outcome, RemoteButton,
    Repo, Switch, Tick, View, Wanted,
};
use asya_for_git_model::{CommitText, FailureKind, LineKind, RemoteAddress, RemoteName};
use asya_for_git_store::Draft;
use common::{branch, commit, done, path, run, yard, yard_with};
use tokio_util::sync::CancellationToken;

const WISH: DiffWish = DiffWish { look: DiffLook { view: View::Unified, tab_width: 4 }, hide_whitespace: false, anyway: false };

async fn view(repo: &Repo, name: &str) -> DiffView {
    let status = repo.status().unwrap();
    let wanted = Wanted::from(status.changes.iter().find(|change| change.path == path(name)).unwrap());
    repo.diff(&Compared::WorkingTree, &wanted, WISH).await.unwrap().remove(0)
}

fn tick(repo: &Repo, name: &str) -> Tick {
    let changes = repo.changes(&ChangeFilter::default()).unwrap();
    changes.window(changes.row_of(&path(name)).unwrap(), 1)[0].tick
}

#[tokio::test(flavor = "multi_thread")]
async fn only_what_is_chosen_is_committed() {
    let yard = yard();
    let root = yard.boat("lamp", &[("a", "one\n"), ("b", "one\n")]);
    fs::write(root.join("a"), "two\n").unwrap();
    fs::write(root.join("b"), "two\n").unwrap();
    let repo = yard.open(&root).await;
    repo.choose(&[path("b")], false);
    repo.keep_draft(Draft::new("Turn", "", Vec::new()));
    let changes = repo.changes(&ChangeFilter::default()).unwrap();
    assert_eq!((changes.count(), changes.chosen(), changes.tick_all()), (2, 1, Tick::Some));
    let answer = done(&repo, commit("Turn")).await;
    assert!(answer.undo.is_some() && answer.notes.is_empty());
    assert_eq!(yard.git(&root, &["show", "--format=%s", "--name-only"]), "Turn\n\na");
    assert_eq!(tick(&repo, "b"), Tick::Nothing, "what was left out stays out");
    assert_eq!(repo.draft(), None);
    // And back: the message returns with the changes.
    let seen = repo.status().unwrap().head.commit().unwrap().clone();
    done(&repo, Command::UndoCommit(seen)).await;
    assert_eq!(repo.draft().unwrap().summary, "Turn");
    assert_eq!(repo.changes(&ChangeFilter::default()).unwrap().count(), 2);
}

/// The user wanted it gone, and somebody brought it back: nothing is committed, and the list is right again.
#[tokio::test(flavor = "multi_thread")]
async fn a_deleted_file_that_is_back_is_not_committed_as_deleted() {
    let yard = yard();
    let root = yard.boat("lamp", &[("a", "one\n")]);
    fs::remove_file(root.join("a")).unwrap();
    let repo = yard.open(&root).await;
    fs::write(root.join("a"), "one\n").unwrap();
    let failure = run(&repo, commit("Gone")).await.unwrap_err();
    // The watch may have seen it first, and then nothing is chosen any more.
    assert!(matches!(failure.kind, FailureKind::ChangedMeanwhile | FailureKind::NothingToCommit), "{failure:?}");
    assert_eq!(yard.git(&root, &["log", "--format=%s"]), "first");
    assert!(repo.status().unwrap().is_clean());
}

#[tokio::test(flavor = "multi_thread")]
async fn chosen_lines_stay_chosen_while_the_file_changes() {
    let yard = yard();
    let root = yard.boat("lamp", &[("a", "1\n2\n3\n")]);
    fs::write(root.join("a"), "1\nkeep\n2\nleave\n3\n").unwrap();
    let repo = yard.open(&root).await;
    let before = view(&repo, "a").await;
    let leave = before.window(0, 20).into_iter().find_map(|row| match row {
        DiffRow::Line(cell) if cell.text == "leave" => cell.place,
        _ => None,
    });
    let (hunk, line) = leave.unwrap();
    repo.choose_lines(&before, hunk, &[line], false);
    assert_eq!(tick(&repo, "a"), Tick::Some);
    // Somebody writes another line above it.
    fs::write(root.join("a"), "new\n1\nkeep\n2\nleave\n3\n").unwrap();
    repo.refresh().await.unwrap();
    assert_eq!(tick(&repo, "a"), Tick::Some);
    done(&repo, commit("Some")).await;
    assert_eq!(yard.git(&root, &["show", "HEAD:a"]), "new\n1\nkeep\n2\n3");
    assert_eq!(fs::read_to_string(root.join("a")).unwrap(), "new\n1\nkeep\n2\nleave\n3\n");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_diff_has_colours_words_and_can_be_expanded() {
    let yard = yard();
    let lines = |middle: &str| (0..40).map(|n| if n == 20 { format!("{middle}\n") } else { format!("// {n}\n") }).collect::<String>();
    let root = yard.boat("lamp", &[("a.rs", &lines("let lamp = 1;"))]);
    fs::write(root.join("a.rs"), lines("let lamp = 2;")).unwrap();
    let repo = yard.open(&root).await;
    let mut view = view(&repo, "a.rs").await;
    let count = view.count();
    let cells: Vec<_> =
        view.window(0, count).into_iter().filter_map(|row| if let DiffRow::Line(cell) = row { Some(cell) } else { None }).collect();
    let added = cells.iter().find(|cell| cell.kind == LineKind::Added).unwrap();
    assert!(!added.colours.is_empty() && !added.words.is_empty());
    assert!(added.words.iter().all(|range| added.text.get(range.clone()).is_some()));
    view.expand_all(true);
    assert!(view.count() > count);
    assert_eq!(view.search("// 39").found.len(), 1);
    view.set_view(View::SideBySide);
    assert!(view.window(0, 100).iter().any(|row| matches!(row, DiffRow::Pair(Some(_), Some(_)))));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_switch_with_changes_asks_and_loses_nothing() {
    let yard = yard();
    let root = yard.boat("lamp", &[("a", "one\n")]);
    yard.git(&root, &["branch", "bow"]);
    fs::write(root.join("a"), "two\n").unwrap();
    let repo = yard.open(&root).await;
    let switch = |to: &str, carry| Command::Switch { to: Switch::Branch(branch(to)), carry };
    assert_eq!(run(&repo, switch("bow", None)).await, Ok(Outcome::Ask(Ask::Changes)));
    let stash = Some(Carry::Stash { replace: false });
    assert!(!done(&repo, switch("bow", stash)).await.words.is_empty());
    assert_eq!(repo.status().unwrap().head.branch(), Some(&branch("bow")));
    let list = repo.branches("").await.unwrap();
    assert!(list.default.unwrap().has_stash);
    done(&repo, switch("main", None)).await;
    fs::write(root.join("a"), "three\n").unwrap();
    assert_eq!(run(&repo, switch("bow", stash)).await, Ok(Outcome::Ask(Ask::ReplaceStash)));
    assert_eq!(fs::read_to_string(root.join("a")).unwrap(), "three\n");
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_trash_nothing_goes_unasked() {
    let yard = yard_with("http://127.0.0.1:9", false);
    let root = yard.boat("lamp", &[("a", "one\n")]);
    fs::write(root.join("a"), "two\n").unwrap();
    let repo = yard.open(&root).await;
    let discard = |for_good| Command::Discard { files: vec![path("a")], for_good };
    assert_eq!(run(&repo, discard(false)).await, Ok(Outcome::Ask(Ask::NoTrash(vec![path("a")]))));
    assert_eq!(fs::read_to_string(root.join("a")).unwrap(), "two\n");
    done(&repo, discard(true)).await;
    assert_eq!(fs::read_to_string(root.join("a")).unwrap(), "one\n");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_button_follows_the_branch_to_its_remote() {
    let yard = yard();
    let root = yard.boat("lamp", &[("a", "one\n")]);
    fs::create_dir(yard.path("bare")).unwrap();
    yard.git(&yard.path("bare"), &["init", "-q", "--bare"]);
    let repo = yard.open(&root).await;
    let origin = RemoteName::origin();
    assert_eq!(repo.remote_button(), Some(RemoteButton::PublishRepository));
    let address = RemoteAddress::parse(yard.path("bare").to_str().unwrap()).unwrap();
    done(&repo, Command::AddRemote(origin.clone(), address)).await;
    assert_eq!(repo.remote_button(), Some(RemoteButton::PublishBranch(origin.clone())));
    done(&repo, Command::Publish(origin.clone())).await;
    assert_eq!(repo.remote_button(), Some(RemoteButton::Fetch(origin.clone())));

    fs::write(root.join("a"), "two\n").unwrap();
    repo.refresh().await.unwrap();
    done(&repo, commit("second")).await;
    assert_eq!(repo.remote_button(), Some(RemoteButton::Push { remote: origin.clone(), ahead: 1 }));
    let history = repo.history(&HistoryOf::Here).await.unwrap();
    let rows = repo.commits(&history, 0, 10).await.unwrap();
    assert_eq!(rows.iter().map(|row| row.is_not_pushed).collect::<Vec<_>>(), [true, false]);
    done(&repo, Command::Push { without_hooks: false }).await;

    // Made anew here: all that is only at the remote was ours.
    let options = CommitOptions { amend: true, ..CommitOptions::default() };
    done(&repo, Command::Commit(CommitText { summary: "Second".into(), ..CommitText::default() }, options)).await;
    assert_eq!(repo.remote_button(), Some(RemoteButton::ForcePush { remote: origin.clone(), ahead: 1, behind: 1 }));
    let replaced = repo.force_push().await.unwrap();
    assert_eq!(replaced.commits.iter().map(|commit| commit.summary.as_str()).collect::<Vec<_>>(), ["second"]);
    done(&repo, Command::ForcePush(replaced.seen)).await;
    assert_eq!(repo.remote_button(), Some(RemoteButton::Fetch(origin.clone())));
    done(&repo, Command::Fetch(Some(origin))).await;
    assert!(repo.fetched().is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn what_was_stopped_before_it_began_does_nothing() {
    let yard = yard();
    let root = yard.boat("lamp", &[("a", "one\n")]);
    fs::write(root.join("a"), "two\n").unwrap();
    let repo = yard.open(&root).await;
    let stop = CancellationToken::new();
    stop.cancel();
    assert_eq!(repo.run(commit("never"), stop).await.unwrap_err().kind, FailureKind::Cancelled);
    assert_eq!(yard.git(&root, &["log", "--format=%s"]), "first");
}

/// The caller is gone and the app ends, while a hook still runs: the commit is whole.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn the_end_in_the_middle_waits_for_what_writes() {
    use std::os::unix::fs::PermissionsExt as _;
    let yard = yard();
    let root = yard.boat("lamp", &[("a", "one\n")]);
    fs::write(root.join("a"), "two\n").unwrap();
    let hook = root.join(".git/hooks/pre-commit");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    fs::write(&hook, "#!/bin/sh\ntouch begun\nsleep 1\n").unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    let repo = yard.open(&root).await;
    let asked = tokio::spawn({
        let repo = repo.clone();
        async move { run(&repo, commit("second")).await }
    });
    let begun = async {
        while !root.join("begun").exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(20), begun).await.unwrap();
    assert_eq!(repo.running().unwrap().words, "Committing");
    asked.abort();
    yard.core.settle().await;
    assert_eq!(yard.git(&root, &["log", "-1", "--format=%s"]), "second");
    assert!(repo.running().is_none());
    assert_eq!(repo.branches("").await.unwrap_err().kind, FailureKind::Cancelled, "it was left");
}
