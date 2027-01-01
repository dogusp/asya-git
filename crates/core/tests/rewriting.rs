//! What changes the history, worktrees and tags, through the core: what is said, what can be taken back, and that open work stays.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failing step of a test is a failing test")]

mod common;

use std::{fs, path::Path};

use asya_for_git_core::{
    Action, Ask, Checkout, Command, Done, Event, HistoryOf, KeptFrom, MergeKind, Opening, Outcome, Part, Repo, Side, Step, Switch,
    UndoState,
};
use asya_for_git_model::{CommitText, FailureKind, ObjectId, OperationKind, Revision, TagName};
use common::{Yard, branch, commit, done, path, run, yard};

fn id(yard: &Yard, root: &Path, name: &str) -> ObjectId {
    ObjectId::parse(&yard.git(root, &["rev-parse", name])).unwrap()
}

fn log(yard: &Yard, root: &Path) -> String {
    yard.git(root, &["log", "--format=%s"])
}

/// A file with this content, committed.
async fn step(repo: &Repo, root: &Path, file: &str, content: &str, summary: &str) {
    fs::write(root.join(file), content).unwrap();
    repo.refresh().await.unwrap();
    done(repo, commit(summary)).await;
}

async fn back(repo: &Repo, answer: Done) {
    done(repo, Command::TakeBack(answer.undo.unwrap())).await;
}

/// `main` has "first" and "main"; `bow`, which is checked out, has "first", "one" and "two".
async fn two_lines(yard: &Yard, root: &Path) -> Repo {
    let repo = yard.open(root).await;
    let create = Command::CreateBranch { name: branch("bow"), from: None, follow: false, switch: None };
    done(&repo, create).await;
    step(&repo, root, "m", "m\n", "main").await;
    done(&repo, Command::Switch { to: Switch::Branch(branch("bow")), carry: None }).await;
    step(&repo, root, "b", "1\n", "one").await;
    step(&repo, root, "b", "2\n", "two").await;
    repo
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rebase_goes_through_and_can_be_taken_back() {
    let yard = yard();
    let root = yard.boat("lamp", &[("a", "one\n")]);
    let repo = two_lines(&yard, &root).await;
    let before = id(&yard, &root, "HEAD");
    let answer = done(&repo, Command::Rebase(Revision::Ref(branch("main").to_ref()))).await;
    assert_eq!(log(&yard, &root), "two\none\nmain\nfirst");
    assert_eq!(repo.branch(), Some(branch("bow")));
    back(&repo, answer).await;
    assert_eq!(id(&yard, &root, "HEAD"), before);
}

/// It stops in the middle. Only what may be done then is offered, and giving up brings everything back.
#[tokio::test(flavor = "multi_thread")]
async fn a_rebase_with_a_conflict_waits_and_is_given_up() {
    let yard = yard();
    let root = yard.boat("lamp", &[("b", "0\n")]);
    let repo = two_lines(&yard, &root).await;
    done(&repo, Command::Switch { to: Switch::Branch(branch("main")), carry: None }).await;
    step(&repo, &root, "b", "other\n", "other").await;
    done(&repo, Command::Switch { to: Switch::Branch(branch("bow")), carry: None }).await;
    let before = id(&yard, &root, "HEAD");
    let stopped = run(&repo, Command::Rebase(Revision::Ref(branch("main").to_ref()))).await;
    assert!(matches!(&stopped, Ok(Outcome::Ask(Ask::Solve { conflicts, .. })) if conflicts.len() == 1), "{stopped:?}");
    assert_eq!(repo.status().unwrap().operation.as_ref().unwrap().kind, OperationKind::Rebase);
    let possible = repo.possible();
    assert_eq!(possible.why_not(Action::NewBranch), Some("Finish the rebase first"));
    assert!(possible.can(Action::NewWorktree));
    // The file with its marks and its conflict comes back.
    let marks = fs::read_to_string(root.join("b")).unwrap();
    let solved = done(&repo, Command::SolveWith(path("b"), Side::Theirs)).await;
    let undos = repo.undos().await.unwrap();
    let held = undos.iter().find(|undo| Some(undo.number) == solved.undo).unwrap();
    assert_eq!((solved.kept, held.state, held.kept.len()), (None, UndoState::Ready, 1));
    assert_eq!(repo.status().unwrap().conflicts().count(), 0);
    back(&repo, solved).await;
    assert_eq!((fs::read_to_string(root.join("b")).unwrap(), repo.status().unwrap().conflicts().count()), (marks, 1));
    let given_up = done(&repo, Command::GiveUp(repo.waiting().unwrap())).await;
    assert!(given_up.undo.is_none() && given_up.kept.is_some());
    assert_eq!(id(&yard, &root, "HEAD"), before);
    assert!(repo.status().unwrap().operation.is_none() && repo.possible().can(Action::NewBranch));
    assert_eq!(fs::read_to_string(root.join("b")).unwrap(), "2\n");
}

#[tokio::test(flavor = "multi_thread")]
async fn solved_conflicts_are_looked_at_saved_and_taken_back_one_by_one() {
    let yard = yard();
    let root = yard.boat("lamp", &[("a", "1\n"), ("b", "1\n")]);
    let repo = yard.open(&root).await;
    done(&repo, Command::CreateBranch { name: branch("bow"), from: None, follow: false, switch: None }).await;
    fs::write(root.join("a"), "main\n").unwrap();
    step(&repo, &root, "b", "main\n", "main").await;
    done(&repo, Command::Switch { to: Switch::Branch(branch("bow")), carry: None }).await;
    fs::write(root.join("a"), "bow\n").unwrap();
    step(&repo, &root, "b", "bow\n", "bow").await;
    let merge = Command::Merge { other: branch("main").to_ref(), seen: id(&yard, &root, "main"), kind: MergeKind::Merge };
    assert!(matches!(run(&repo, merge).await, Ok(Outcome::Ask(Ask::Solve { conflicts, .. })) if conflicts.len() == 2));
    fs::write(root.join("a"), "half\n").unwrap();
    done(&repo, Command::SolveWith(path("a"), Side::Ours)).await;
    let number = done(&repo, Command::SolveWith(path("b"), Side::Ours)).await.undo.unwrap();

    let kept = repo.kept(number).await.unwrap();
    let files: Vec<_> = kept.files.iter().map(|file| (file.path.to_string(), file.of)).collect();
    assert_eq!(files, [("b".into(), KeptFrom::Solving), ("a".into(), KeptFrom::Solving)], "the newest first");
    let copy = yard.path("copy");
    repo.save_kept(number, &kept.files[1], &copy).await.unwrap();
    assert_eq!(fs::read_to_string(&copy).unwrap(), "half\n");
    assert_eq!(repo.save_kept(number, &kept.files[1], &copy).await.unwrap_err().kind, FailureKind::Exists("copy".into()));

    let first = done(&repo, Command::TakeBack(number)).await;
    assert_eq!((first.undo, repo.status().unwrap().conflicts().count()), (Some(number), 1));
    assert!(first.words.contains("before it") && first.notes.is_empty(), "{first:?}");
    let second = done(&repo, Command::TakeBack(number)).await;
    assert_eq!((second.undo, repo.status().unwrap().conflicts().count()), (None, 2));
    assert_eq!(second.words, "It was taken back.");
    assert_eq!(fs::read_to_string(root.join("a")).unwrap(), "half\n");
}

#[tokio::test(flavor = "multi_thread")]
async fn commits_are_copied_joined_and_reverted_and_all_of_it_goes_back() {
    let yard = yard();
    let root = yard.boat("lamp", &[("a", "one\n")]);
    let repo = two_lines(&yard, &root).await;
    let (one, two) = (id(&yard, &root, "HEAD~1"), id(&yard, &root, "HEAD"));
    let base = id(&yard, &root, "HEAD~2");

    let message = CommitText { summary: "both".into(), ..CommitText::default() };
    let steps = vec![Step::Pick(one.clone()), Step::Squash(two.clone())];
    let joined = Command::Rewrite { base: Some(base.clone()), seen: two.clone(), steps, message: Some(message) };
    let answer = done(&repo, joined.clone()).await;
    assert_eq!(log(&yard, &root), "both\nfirst");
    assert_eq!(fs::read_to_string(root.join("b")).unwrap(), "2\n");
    assert!(run(&repo, joined).await.is_err(), "these are not the commits any more that the user saw");
    back(&repo, answer).await;
    assert_eq!(log(&yard, &root), "two\none\nfirst");

    let answer = done(&repo, Command::Revert(vec![two.clone()])).await;
    assert_eq!(fs::read_to_string(root.join("b")).unwrap(), "1\n");
    back(&repo, answer).await;

    done(&repo, Command::Switch { to: Switch::Branch(branch("main")), carry: None }).await;
    let answer = done(&repo, Command::CherryPick(vec![one, two], None)).await;
    assert_eq!(answer.words, "Cherry-picked 2 commits.");
    assert_eq!(log(&yard, &root), "two\none\nmain\nfirst");
    back(&repo, answer).await;
    assert_eq!(log(&yard, &root), "main\nfirst");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tag_comes_goes_and_comes_back() {
    let yard = yard();
    let root = yard.boat("lamp", &[]);
    let repo = yard.open(&root).await;
    let (name, at) = (TagName::new("v1").unwrap(), id(&yard, &root, "HEAD"));
    done(&repo, Command::CreateTag { name: name.clone(), at: at.clone(), message: Some("The first".into()) }).await;
    let tags = repo.tags().await.unwrap();
    assert_eq!((tags.len(), &tags[0].commit, tags[0].message.as_deref()), (1, &at, Some("The first")));
    let history = repo.history(&HistoryOf::Here).await.unwrap();
    assert_eq!(repo.commits(&history, 0, 1).await.unwrap()[0].commit.tags, std::slice::from_ref(&name));
    let answer = done(&repo, Command::DeleteTag(name, None)).await;
    assert!(repo.tags().await.unwrap().is_empty());
    back(&repo, answer).await;
    assert_eq!(repo.tags().await.unwrap(), tags);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_worktree_is_made_moved_locked_and_goes_to_the_trash() {
    let yard = yard();
    let root = yard.boat("lamp", &[("a", "one\n")]);
    let repo = yard.open(&root).await;
    let (first, second) = (yard.path("first"), yard.path("second"));
    done(&repo, Command::AddWorktree(first.clone(), Checkout::New { name: branch("oar"), from: Revision::Head })).await;
    done(&repo, Command::MoveWorktree { from: first.clone(), to: second.clone() }).await;
    assert!(!first.exists() && second.join("a").exists());
    fs::write(second.join("new"), "work\n").unwrap();
    let told = repo.leaving(&second).await.unwrap();
    assert_eq!((told.uncommitted, told.ignored), (1, 0));
    let remove = Command::RemoveWorktree { folder: second.clone(), told, for_good: false };
    done(&repo, Command::LockWorktree(second.clone(), Some("on a stick".into()))).await;
    assert!(!matches!(run(&repo, remove.clone()).await, Ok(Outcome::Done(_))));
    assert!(second.join("new").exists());
    done(&repo, Command::LockWorktree(second.clone(), None)).await;
    done(&repo, remove).await;
    assert!(!second.exists());
    assert_eq!(repo.worktrees().await.unwrap().len(), 1);
    let kept = fs::read_dir(yard.path("trash")).unwrap().next().unwrap().unwrap().path();
    assert_eq!(fs::read_to_string(kept.join("new")).unwrap(), "work\n");
    // The repository itself was open all the time.
    let Opening::Ready(_) = yard.core.open(repo.id()).await.unwrap() else { panic!("it starts nothing") };
}

/// Typing above the list asks git nothing, and a menu knows the default branch and the stash.
#[tokio::test(flavor = "multi_thread")]
async fn what_is_possible_follows_every_command() {
    let yard = yard();
    let root = yard.boat("lamp", &[("a", "one\n")]);
    let repo = yard.open(&root).await;
    yard.until(|| repo.known_branches().is_some()).await;
    assert_eq!(repo.possible().why_not(Action::Merge), Some("There is no other branch"));
    assert_eq!(repo.possible().why_not(Action::Push), Some("This repository has no remote"));
    done(&repo, Command::CreateBranch { name: branch("bow"), from: None, follow: false, switch: None }).await;
    assert!(repo.possible().can(Action::Merge));
    assert_eq!(repo.possible().default_branch.as_deref(), Some("main"));
    done(&repo, Command::Switch { to: Switch::Branch(branch("bow")), carry: None }).await;
    assert!(repo.possible().can(Action::DeleteBranch) && !repo.possible().can(Action::StashAll));
    fs::write(root.join("a"), "two\n").unwrap();
    repo.refresh().await.unwrap();
    assert!(repo.possible().can(Action::StashAll) && !repo.possible().can(Action::StashedChanges));
    done(&repo, Command::Stash { replace: false }).await;
    assert!(!repo.possible().can(Action::StashAll) && repo.possible().can(Action::StashedChanges));
    let all = repo.all_branches().await.unwrap();
    assert_eq!(all.matching("BO").other.len() + all.matching("BO").recent.len(), 1);
    assert!(all.matching("keel").default.is_none());
    assert!(yard.heard(&Event::Changed(repo.id(), Part::Refs)));
}
