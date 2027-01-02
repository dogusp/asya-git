//! One repository: choosing, committing, questions that come back, remotes, stopping, and the end in the middle.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failing step of a test is a failing test")]

mod common;

use std::fs;
#[cfg(unix)]
use std::time::Duration;

#[cfg(unix)]
use asya_for_git_core::Event;
use asya_for_git_core::{
    Ask, Carry, ChangeFilter, Command, CommitOptions, Compared, DiffLook, DiffRow, DiffView, DiffWish, HistoryOf, MergeKind, Outcome,
    Pushed, RemoteButton, Repo, Switch, Tick, View, Waiting, Wanted,
};
use asya_for_git_model::{CommitText, FailureKind, LineKind, ObjectId, Operation, OperationKind, RemoteAddress, RemoteName};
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
    assert_ne!(done(&repo, switch("bow", stash)).await.words, "");
    assert_eq!(repo.status().unwrap().head.branch(), Some(&branch("bow")));
    let list = repo.branches("").await.unwrap();
    assert!(list.default.unwrap().has_stash);
    done(&repo, switch("main", None)).await;
    fs::write(root.join("a"), "three\n").unwrap();
    let Ok(Outcome::Ask(Ask::ReplaceStash(again))) = run(&repo, switch("bow", stash)).await else { panic!("there is one") };
    assert_eq!(fs::read_to_string(root.join("a")).unwrap(), "three\n");
    done(&repo, *again).await;
    assert_eq!(repo.branch(), Some(branch("bow")));
}

/// The branch is made before the stash is in the way, so only the rest is done with the user's yes.
#[tokio::test(flavor = "multi_thread")]
async fn a_new_branch_that_has_to_wait_for_an_answer_is_not_made_twice() {
    let yard = yard();
    let root = yard.boat("lamp", &[("a", "one\n")]);
    fs::write(root.join("a"), "two\n").unwrap();
    let repo = yard.open(&root).await;
    done(&repo, Command::Stash { replace: false }).await;
    fs::write(root.join("a"), "three\n").unwrap();
    let switch = Some(Carry::Stash { replace: false });
    let answer = done(&repo, Command::CreateBranch { name: branch("bow"), from: None, follow: false, switch }).await;
    assert_ne!(answer.words, "");
    let Some(Ask::ReplaceStash(again)) = answer.ask else { panic!("there is a stash") };
    assert_eq!(repo.branch(), Some(branch("main")));
    done(&repo, *again).await;
    assert_eq!(repo.branch(), Some(branch("bow")));
}

/// Something else was done in a terminal since the user looked.
#[tokio::test(flavor = "multi_thread")]
async fn only_what_the_user_saw_waiting_is_given_up() {
    let yard = yard();
    let root = yard.boat("lamp", &[("a", "one\n")]);
    yard.git(&root, &["branch", "bow"]);
    let commit_of = |text: &str| {
        fs::write(root.join("a"), text).unwrap();
        yard.git(&root, &["commit", "-qam", text]);
        ObjectId::parse(&yard.git(&root, &["rev-parse", "HEAD"])).unwrap()
    };
    commit_of("two");
    yard.git(&root, &["switch", "-q", "bow"]);
    let seen = commit_of("three");
    yard.git(&root, &["switch", "-q", "main"]);
    let repo = yard.open(&root).await;
    let merge = Command::Merge { other: branch("bow").to_ref(), seen, kind: MergeKind::Merge };
    assert!(matches!(run(&repo, merge).await, Ok(Outcome::Ask(Ask::Solve { .. }))));
    let waiting = repo.waiting().unwrap();
    let rebase = Operation { kind: OperationKind::Rebase, ..waiting.operation.clone() };
    for other in [
        Waiting { head: None, ..waiting.clone() },
        Waiting { operation: rebase, ..waiting.clone() },
        Waiting { branch: None, ..waiting.clone() },
    ] {
        let go_on = Command::GoOn { waiting: other.clone(), message: None, without_hooks: false };
        for command in [go_on, Command::Skip(other.clone()), Command::GiveUp(other)] {
            assert_eq!(run(&repo, command).await.unwrap_err().kind, FailureKind::ChangedMeanwhile);
        }
    }
    assert_eq!(repo.waiting().as_ref(), Some(&waiting));
    done(&repo, Command::GiveUp(waiting)).await;
    assert!(repo.waiting().is_none());
    assert_eq!(fs::read_to_string(root.join("a")).unwrap(), "two");
}

/// The user looks at another file before they discard lines of the first.
#[tokio::test(flavor = "multi_thread")]
async fn lines_are_discarded_of_the_diff_they_were_chosen_in() {
    let yard = yard();
    let root = yard.boat("lamp", &[("a", "one\n"), ("b", "one\n")]);
    fs::write(root.join("a"), "one\ntwo\n").unwrap();
    fs::write(root.join("b"), "one\ntwo\n").unwrap();
    let repo = yard.open(&root).await;
    let seen = view(&repo, "a").await;
    let _other = view(&repo, "b").await;
    // The line around it stands at 0, the new one at 1.
    done(&repo, seen.discard(vec![vec![1]])).await;
    assert_eq!(fs::read_to_string(root.join("a")).unwrap(), "one\n");
    assert_eq!(fs::read_to_string(root.join("b")).unwrap(), "one\ntwo\n");
    // Another content is not the one they were chosen in.
    fs::write(root.join("a"), "one\nthree\n").unwrap();
    assert_eq!(run(&repo, seen.discard(vec![vec![1]])).await.unwrap_err().kind, FailureKind::ChangedMeanwhile);
    assert_eq!(fs::read_to_string(root.join("a")).unwrap(), "one\nthree\n");
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_trash_nothing_goes_unasked() {
    let yard = yard_with("http://127.0.0.1:9", false);
    let root = yard.boat("lamp", &[("a", "one\n")]);
    fs::write(root.join("a"), "two\n").unwrap();
    let repo = yard.open(&root).await;
    let asked = async || {
        let answer = run(&repo, Command::Discard(vec![path("a")])).await;
        let Ok(Outcome::Ask(Ask::NoTrash { files, then })) = answer else { panic!("there is no trash") };
        assert_eq!(files, [path("a")]);
        *then
    };
    let agreed = asked().await;
    assert_eq!(fs::read_to_string(root.join("a")).unwrap(), "two\n");
    // What was written after the question is not what the user gave away.
    fs::write(root.join("a"), "three\n").unwrap();
    assert_eq!(run(&repo, agreed).await.unwrap_err().kind, FailureKind::ChangedMeanwhile);
    assert_eq!(fs::read_to_string(root.join("a")).unwrap(), "three\n");
    let agreed = asked().await;
    done(&repo, agreed).await;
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
    let pushed = async || repo.last_commit().await.unwrap().unwrap().pushed;
    let marked = async || {
        let history = repo.history(&HistoryOf::Here).await.unwrap();
        repo.commits(&history, 0, 10).await.unwrap().iter().map(|row| row.is_not_pushed).collect::<Vec<_>>()
    };
    assert_eq!((pushed().await, marked().await), (Pushed::NoRemote, vec![false]));
    let address = RemoteAddress::parse(yard.path("bare").to_str().unwrap()).unwrap();
    done(&repo, Command::AddRemote(origin.clone(), address)).await;
    assert_eq!(repo.remote_button(), Some(RemoteButton::PublishBranch(origin.clone())));
    // Nothing is known of this remote yet, and nothing was sent there.
    assert_eq!((pushed().await, marked().await), (Pushed::No, vec![true]));
    let other = run(&repo, Command::Publish(origin.clone(), branch("bow"))).await;
    assert_eq!(other.unwrap_err().kind, FailureKind::ChangedMeanwhile, "the user saw another branch");
    done(&repo, Command::Publish(origin.clone(), branch("main"))).await;
    assert_eq!(repo.remote_button(), Some(RemoteButton::Fetch(origin.clone())));
    assert_eq!((pushed().await, marked().await), (Pushed::Yes, vec![false]));

    fs::write(root.join("a"), "two\n").unwrap();
    repo.refresh().await.unwrap();
    done(&repo, commit("second")).await;
    assert_eq!(repo.remote_button(), Some(RemoteButton::Push { remote: origin.clone(), ahead: 1 }));
    assert_eq!((pushed().await, marked().await), (Pushed::No, vec![true, false]));
    let push = |name: &str| Command::Push { branch: branch(name), without_hooks: false };
    assert_eq!(run(&repo, push("bow")).await.unwrap_err().kind, FailureKind::ChangedMeanwhile);
    done(&repo, push("main")).await;

    // Made anew here: all that is only at the remote was ours.
    let amend = |seen: &str| {
        let options =
            CommitOptions { amend: Some(ObjectId::parse(&yard.git(&root, &["rev-parse", seen])).unwrap()), ..CommitOptions::default() };
        Command::Commit(CommitText { summary: "Second".into(), ..CommitText::default() }, options)
    };
    let older = run(&repo, amend("HEAD~1")).await;
    assert_eq!(older.unwrap_err().kind, FailureKind::ChangedMeanwhile, "the box was filled from another commit");
    done(&repo, amend("HEAD")).await;
    assert_eq!(repo.remote_button(), Some(RemoteButton::ForcePush { remote: origin.clone(), ahead: 1, behind: 1 }));
    let replaced = repo.force_push().await.unwrap();
    assert_eq!(replaced.commits.iter().map(|commit| commit.summary.as_str()).collect::<Vec<_>>(), ["second"]);
    done(&repo, Command::ForcePush { branch: replaced.branch, seen: replaced.seen }).await;
    assert_eq!(repo.remote_button(), Some(RemoteButton::Fetch(origin.clone())));
    done(&repo, Command::Fetch(Some(origin))).await;
    assert!(repo.fetched().is_some());
}

/// Commits run while another program writes and the watch looks: nothing goes into a commit that was not seen, and at the end the list is right.
#[tokio::test(flavor = "multi_thread")]
async fn commands_and_the_watch_do_not_disturb_each_other() {
    let yard = yard();
    let root = yard.boat("lamp", &[("a", "0\n")]);
    let repo = yard.open(&root).await;
    for number in 1..=8 {
        fs::write(root.join("a"), format!("{number}\n")).unwrap();
        repo.refresh().await.unwrap();
        let commit = commit(&number.to_string());
        let (committed, ()) = tokio::join!(run(&repo, commit), async {
            tokio::task::yield_now().await;
            fs::write(root.join(format!("later-{number}")), "later\n").unwrap();
        });
        committed.unwrap();
        // What came meanwhile is left out of the next one.
        repo.refresh().await.unwrap();
        repo.choose(&[path(&format!("later-{number}"))], false);
    }
    assert_eq!(yard.git(&root, &["log", "--format=%s"]), "8\n7\n6\n5\n4\n3\n2\n1\nfirst");
    assert_eq!(yard.git(&root, &["log", "--format=", "--name-only", "-8"]).lines().filter(|line| *line != "a").count(), 0);
    yard.until(|| repo.status().is_some_and(|status| status.changes.len() == 8)).await;
    assert_eq!(repo.changes(&ChangeFilter::default()).unwrap().chosen(), 0);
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
    let yard = yard();
    let root = yard.boat("lamp", &[("a", "one\n")]);
    fs::write(root.join("a"), "two\n").unwrap();
    let hook = root.join(".git/hooks/pre-commit");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    fs::write(&hook, "#!/bin/sh\ntouch begun\nsleep 1\n").unwrap();
    common::can_run(&hook);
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
    // The wait has a limit, which a very busy computer reaches after the commit and before the command has tidied up.
    yard.until(|| repo.running().is_none()).await;
    assert_eq!(repo.branches("").await.unwrap_err().kind, FailureKind::Cancelled, "it was left");
}

/// What a hook says is there while it runs, and stays after it refused until the user does the next thing.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn the_words_of_a_hook_are_there_while_it_runs_and_after_it_refused() {
    let yard = yard();
    let root = yard.boat("lamp", &[("a", "one\n")]);
    fs::write(root.join("a"), "two\n").unwrap();
    common::hook(
        &root,
        "pre-commit",
        "[ ! -e calm ] || exit 0; echo looking; while [ ! -e heard ]; do sleep 0.05; done; echo 'a: not today' >&2; exit 1",
    );
    let repo = yard.open(&root).await;
    let asked = tokio::spawn({
        let repo = repo.clone();
        async move { run(&repo, commit("second")).await }
    });
    yard.until(|| repo.hook_lines() == ["looking"]).await;
    assert!(repo.running().is_some());
    let told = yard.events.lock().unwrap().iter().filter(|event| matches!(event, Event::Running(_))).count();
    fs::write(root.join("heard"), "").unwrap();
    let failure = asked.await.unwrap().unwrap_err();
    assert_eq!(failure.kind, FailureKind::Hook("pre-commit".into()));
    assert_eq!(repo.hook_lines(), ["looking", "a: not today"]);
    assert!(yard.events.lock().unwrap().iter().filter(|event| matches!(event, Event::Running(_))).count() > told);

    fs::write(root.join("calm"), "").unwrap();
    done(&repo, commit("second")).await;
    assert_eq!(repo.hook_lines(), Vec::<String>::new());
}

/// It is no file, so nobody is asked whether it may go for good. The user hears that it stays.
#[tokio::test(flavor = "multi_thread")]
async fn a_repository_among_the_files_stays_without_a_trash() {
    let yard = yard_with("http://127.0.0.1:9", false);
    let root = yard.boat("lamp", &[("a", "one\n")]);
    let inner = yard.boat("lamp/b", &[("work", "nowhere else\n")]);
    fs::write(root.join("a"), "two\n").unwrap();
    let repo = yard.open(&root).await;
    let files = [path("a"), path("b")];
    assert_eq!(repo.repositories_among(&files).await.unwrap(), [path("b")]);
    let answer = done(&repo, Command::Discard(files.to_vec())).await;
    assert!(answer.notes[0].text.starts_with("b is a repository of its own"), "{answer:?}");
    let Some(Ask::NoTrash { files, then }) = answer.ask else { panic!("the file can go") };
    assert_eq!(files, [path("a")]);
    done(&repo, *then).await;
    assert_eq!(fs::read_to_string(root.join("a")).unwrap(), "one\n");
    assert_eq!(yard.git(&inner, &["log", "--format=%s"]), "first");
}

/// Both branches stand at the same commit, so only the name says which one was meant.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn what_was_meant_for_one_branch_is_not_done_to_another() {
    let yard = yard();
    let root = yard.boat("lamp", &[("a", "one\n")]);
    yard.git(&root, &["branch", "bow"]);
    common::hook(
        &root,
        "post-checkout",
        &format!(": >'{}'; while [ ! -e '{}' ]; do sleep 0.05; done", yard.path("here").display(), yard.path("go").display()),
    );
    fs::write(root.join("a"), "two\n").unwrap();
    let repo = yard.open(&root).await;
    let switching = tokio::spawn({
        let repo = repo.clone();
        async move { run(&repo, Command::Switch { to: Switch::Branch(branch("bow")), carry: Some(Carry::Bring) }).await }
    });
    // It has its turn then. Before that a commit for `main` would rightly come first.
    yard.until(|| yard.path("here").exists()).await;
    assert_eq!(repo.branch(), Some(branch("main")));
    // All of these are given while the window still shows `main`.
    let (one, two, three, ()) = tokio::join!(
        run(&repo, commit("for main")),
        run(&repo, Command::Stash { replace: false }),
        run(&repo, Command::Rebase(asya_for_git_model::Revision::Head)),
        async { fs::write(yard.path("go"), "").unwrap() }
    );
    for answer in [one, two, three] {
        assert_eq!(answer.unwrap_err().kind, FailureKind::ChangedMeanwhile);
    }
    switching.await.unwrap().unwrap();
    assert_eq!(yard.git(&root, &["log", "--all", "--format=%s"]), "first");
    assert_eq!(fs::read_to_string(root.join("a")).unwrap(), "two\n");
    done(&repo, commit("for bow")).await;
    assert_eq!(yard.git(&root, &["log", "-1", "--format=%s", "bow"]), "for bow");
}

/// The box stores what is typed a moment after the last key, which can be after the button.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_that_was_sent_is_no_draft_any_more() {
    let yard = yard();
    let root = yard.boat("lamp", &[("a", "one\n")]);
    let repo = yard.open(&root).await;
    for (stored, left) in [("Turn", None), ("The next one", Some("The next one"))] {
        fs::write(root.join("a"), format!("{stored}\n")).unwrap();
        repo.refresh().await.unwrap();
        repo.keep_draft(Draft::new("Tur", "", Vec::new()));
        let (answer, ()) = tokio::join!(run(&repo, commit("Turn")), async { repo.keep_draft(Draft::new(stored, "", Vec::new())) });
        answer.unwrap();
        assert_eq!(repo.draft().map(|draft| draft.summary).as_deref(), left);
    }
}

/// A hook can write for ever. Only the end is kept, and it is said that there was more.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_hook_that_writes_without_end_fills_nothing() {
    let yard = yard();
    let root = yard.boat("lamp", &[("a", "one\n")]);
    common::hook(&root, "pre-commit", "yes | head -n 50000 >&2; exit 1");
    fs::write(root.join("a"), "two\n").unwrap();
    let repo = yard.open(&root).await;
    assert!(run(&repo, commit("second")).await.is_err());
    let lines = repo.hook_lines();
    assert_eq!(lines.len(), 201);
    assert!(lines[0].ends_with("earlier lines left out]"), "{}", lines[0]);
}

/// What is looked at is cut, what is copied is not, in a hunk and between two.
#[tokio::test(flavor = "multi_thread")]
async fn a_long_line_is_copied_whole() {
    let yard = yard();
    let (long, longer) = ("x".repeat(6_000), format!("\t{}", "y".repeat(7_000)));
    let lines = |last: &str| format!("{long}\n{}{last}\n", "line\n".repeat(40));
    let root = yard.boat("lamp", &[("a", &lines("end"))]);
    fs::write(root.join("a"), lines(&longer)).unwrap();
    let repo = yard.open(&root).await;
    let mut view = view(&repo, "a").await;
    view.expand_all(true);
    let cells = view.window(0, 100).into_iter().filter_map(|row| if let DiffRow::Line(cell) = row { Some(cell) } else { None });
    let cut: Vec<_> = cells.filter(|cell| cell.cut > 0).collect();
    let [between, inside] = cut.as_slice() else { panic!("{}", cut.len()) };
    assert!(between.place.is_none() && inside.place.is_some());
    assert_eq!(view.text_of(between.place, between.numbers), Some(long));
    assert_eq!(view.text_of(inside.place, inside.numbers), Some(longer));
    assert_eq!(view.text_of(None, asya_for_git_model::LineNumbers { old: None, new: Some(1_000) }), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn before_the_first_commit_there_is_no_last_one() {
    let yard = yard();
    let root = yard.path("lamp");
    fs::create_dir(&root).unwrap();
    yard.git(&root, &["init", "-q"]);
    let repo = yard.open(&root).await;
    assert_eq!(repo.last_commit().await.unwrap(), None);
}

/// While the last commit is changed its own message stands in the box. The draft waits for the next one.
#[tokio::test(flavor = "multi_thread")]
async fn changing_the_last_commit_leaves_the_draft_alone() {
    let yard = yard();
    let root = yard.boat("lamp", &[("a", "one\n")]);
    let repo = yard.open(&root).await;
    let amend = |summary: &str| {
        let options = CommitOptions { amend: repo.status().unwrap().head.commit().cloned(), ..CommitOptions::default() };
        Command::Commit(CommitText { summary: summary.into(), ..CommitText::default() }, options)
    };
    // The second time the draft even says the same.
    for summary in ["First, again", "The next one"] {
        repo.keep_draft(Draft::new("The next one", "It is long.", Vec::new()));
        done(&repo, amend(summary)).await;
        assert_eq!(yard.git(&root, &["log", "--format=%s"]), summary);
        assert_eq!(repo.draft().unwrap().description, "It is long.");
    }
}

/// The next commit would carry the message of the merge otherwise. What was typed since is for that next one.
#[tokio::test(flavor = "multi_thread")]
async fn the_message_of_a_merge_is_no_draft_afterwards() {
    for typed_since in [false, true] {
        let yard = yard();
        let root = yard.boat("lamp", &[("a", "one\n")]);
        yard.git(&root, &["branch", "bow"]);
        let commit_of = |text: &str| {
            fs::write(root.join("a"), text).unwrap();
            yard.git(&root, &["commit", "-qam", text]);
            ObjectId::parse(&yard.git(&root, &["rev-parse", "HEAD"])).unwrap()
        };
        commit_of("two");
        yard.git(&root, &["switch", "-q", "bow"]);
        let seen = commit_of("three");
        yard.git(&root, &["switch", "-q", "main"]);
        let repo = yard.open(&root).await;
        let merge = Command::Merge { other: branch("bow").to_ref(), seen, kind: MergeKind::Merge };
        assert!(matches!(run(&repo, merge).await, Ok(Outcome::Ask(Ask::Solve { .. }))));
        fs::write(root.join("a"), "both").unwrap();
        yard.git(&root, &["add", "a"]);
        repo.refresh().await.unwrap();

        let sent = Draft::new("Join them ", "Both are right.\n", vec!["Ada <ada@boats.example>".into()]);
        let next = Draft::new("The next one", "", Vec::new());
        repo.keep_draft(if typed_since { next.clone() } else { sent });
        let message = "Join them\n\nBoth are right.\n\nCo-authored-by: Ada <ada@boats.example>\n".to_owned();
        let go_on = Command::GoOn { waiting: repo.waiting().unwrap(), message: Some(message.clone()), without_hooks: false };
        done(&repo, go_on).await;
        assert_eq!(yard.git(&root, &["log", "-1", "--format=%B"]), message.trim());
        assert_eq!(repo.draft().map(|draft| draft.summary), typed_since.then_some(next.summary));
    }
}

/// `a` has two new lines, and the second was taken out. What the list and the choice look like a moment later is no matter to the one who pressed the button.
#[tokio::test(flavor = "multi_thread")]
async fn a_commit_after_a_question_has_what_was_seen_or_is_not_made() {
    for meanwhile in ["nothing", "a new file", "a new line", "a whole file", "another branch", "another commit"] {
        let yard = yard();
        let root = yard.boat("lamp", &[("a", "1\n2\n3\n"), ("b", "one\n")]);
        yard.git(&root, &["branch", "bow"]);
        fs::write(root.join("a"), "1\nkeep\n2\nleave\n3\n").unwrap();
        fs::write(root.join("b"), "two\n").unwrap();
        let repo = yard.open(&root).await;
        let diff = view(&repo, "a").await;
        let leave = diff.window(0, 20).into_iter().find_map(|row| match row {
            DiffRow::Line(cell) if cell.text == "leave" => cell.place,
            _ => None,
        });
        let (hunk, line) = leave.unwrap();
        repo.choose_lines(&diff, hunk, &[line], false);
        let seen = repo.seen().await.unwrap();
        assert_eq!(repo.seen().await.unwrap(), seen);
        assert!(!format!("{seen:?}").contains("keep"));

        match meanwhile {
            "a new file" => fs::write(root.join("new"), "1\n").unwrap(),
            "a new line" => fs::write(root.join("a"), "1\nkeep\n2\nleave\n3\nlate\n").unwrap(),
            "a whole file" => fs::write(root.join("b"), "two and more\n").unwrap(),
            "another branch" => drop(yard.git(&root, &["switch", "-q", "bow"])),
            "another commit" => drop(yard.git(&root, &["commit", "-q", "--allow-empty", "-m", "second"])),
            _ => {}
        }
        // The list and the choice follow, and a commit without what was seen would take the new line.
        repo.refresh().await.unwrap();
        let head = yard.git(&root, &["rev-parse", "HEAD"]);
        assert_eq!(repo.seen().await.unwrap() == seen, meanwhile == "nothing", "{meanwhile}");

        let text = CommitText { summary: "Seen".into(), ..CommitText::default() };
        let answer = run(&repo, Command::Commit(text, CommitOptions { seen: Some(seen), ..CommitOptions::default() })).await;
        if ["nothing", "a new file"].contains(&meanwhile) {
            assert!(matches!(answer, Ok(Outcome::Done(_))), "{meanwhile}: {answer:?}");
            assert_eq!(yard.git(&root, &["show", "--format=%s", "--name-only"]), "Seen\n\na\nb");
            assert_eq!(yard.git(&root, &["show", "HEAD:a"]), "1\nkeep\n2\n3");
        } else {
            assert_eq!(answer.unwrap_err().kind, FailureKind::ChangedMeanwhile, "{meanwhile}");
            assert_eq!(yard.git(&root, &["rev-parse", "HEAD"]), head, "{meanwhile}");
            assert_eq!(yard.git(&root, &["diff", "--cached", "--name-only"]), "", "{meanwhile}");
        }
    }
}

/// The names come from a stranger. None of them leads to Git's own files or out of the folder.
#[tokio::test(flavor = "multi_thread")]
async fn the_path_of_a_file_never_leads_out_of_its_repository() {
    let yard = yard();
    let root = yard.boat("lamp", &[("a", "one\n")]);
    let repo = yard.open(&root).await;
    assert_eq!(repo.path_of(&path("a")), Some(repo.folder().join("a")));
    assert_eq!(repo.path_of(&path("new/.gitignore")), Some(repo.folder().join("new").join(".gitignore")));
    assert_eq!((repo.path_of(&path(".git/config")), repo.path_of(&path("sub/.git"))), (None, None));
    #[cfg(windows)]
    for name in [".GIT/config", "git~1/config", ".git. /config", ".. /a", "c:a", "..\\a"] {
        assert_eq!(repo.path_of(&path(name)), None, "{name}");
    }
    #[cfg(target_os = "macos")]
    for name in [".GIT/config", ".g\u{200c}it/config", ".\u{200c}./a"] {
        assert_eq!(repo.path_of(&path(name)), None, "{name}");
    }
    #[cfg(unix)]
    {
        std::fs::write(yard.path("outside"), "").unwrap();
        std::os::unix::fs::symlink(yard.path(""), root.join("way")).unwrap();
        assert_eq!(repo.path_of(&path("way/outside")), None);
    }
}
