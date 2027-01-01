//! Merges, rebases, copies and reverts, with their conflicts, and commits that are made again.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failing step of a test is a failing test")]

mod common;

use asya_for_git_git::{Carry, Control, Joined, MergeKind, MergePreview, Repository, Side, Step, Takes, UndoState};
use asya_for_git_model::{FailureKind, ObjectId, OperationKind, RefName, Revision};
use common::{Boat, Harbour, branch, commit, exists, kind, object, path, read, status, text};

/// `main` and `side` both changed `a`; `side` has a new file too.
fn parted(harbour: &Harbour, format: &str) -> (Boat, ObjectId, ObjectId) {
    let boat = harbour.init("a", &[&format!("--object-format={format}")]);
    boat.write("a", "1\n2\n3\n");
    boat.write("other", "1\n");
    boat.commit("One");
    boat.git(&["checkout", "-q", "-b", "side"]);
    boat.write("a", "1\nside\n3\n");
    boat.write("b", "side\n");
    let side = boat.commit("Side");
    boat.git(&["checkout", "-q", "main"]);
    boat.write("a", "1\nmain\n3\n");
    let main = boat.commit("Main");
    (boat, main, side)
}

/// `main` and `side` have nothing to do with each other's files.
fn apart(harbour: &Harbour) -> (Boat, ObjectId, ObjectId) {
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    boat.commit("One");
    boat.git(&["checkout", "-q", "-b", "side"]);
    boat.write("b", "side\n");
    let side = boat.commit("Side");
    boat.git(&["checkout", "-q", "main"]);
    boat.write("a", "2\n");
    let main = boat.commit("Main");
    (boat, main, side)
}

fn side() -> RefName {
    RefName::new("refs/heads/side").unwrap()
}

fn done(joined: Joined) -> u64 {
    let Joined::Done { undo } = joined else { panic!("{joined:?}") };
    undo
}

fn stopped_at(joined: &Joined, names: &[&str]) {
    let Joined::Stopped { conflicts, why } = joined else { panic!("{joined:?}") };
    assert_eq!((conflicts, why), (&names.iter().map(|name| path(name)).collect::<Vec<_>>(), &None));
}

async fn merge(repository: &Repository, seen: &ObjectId, kind: MergeKind) -> Joined {
    repository.merge(&side(), seen, kind, true, &Control::default()).await.unwrap()
}

#[tokio::test]
async fn a_merge_is_looked_at_made_and_taken_back() {
    let harbour = Harbour::new();
    let (boat, main, tip) = apart(&harbour);
    boat.write(".git/info/exclude", "b\n");
    boat.write("b", "mine\n");
    let repository = harbour.open(&boat).await;
    let ahead = repository.look_ahead(&object(&tip)).await.unwrap();
    assert_eq!((ahead.ahead, ahead.behind, ahead.in_the_way), (1, 1, vec![path("b")]));
    assert!(matches!(ahead.preview, MergePreview::Clean(_)));
    let blocked = repository.merge(&side(), &tip, MergeKind::Merge, true, &Control::default()).await;
    assert_eq!(kind(blocked), FailureKind::WouldOverwrite(vec![path("b")]));
    assert_eq!(read(&boat, "b"), "mine\n");
    std::fs::remove_file(boat.root.join("b")).unwrap();
    assert_eq!(kind(repository.merge(&side(), &main, MergeKind::Merge, true, &Control::default()).await), FailureKind::ChangedMeanwhile);
    let forward = repository.merge(&side(), &tip, MergeKind::FastForward, true, &Control::default()).await;
    assert_eq!(kind(forward), FailureKind::BehindRemote);

    let undo = done(merge(&repository, &tip, MergeKind::Merge).await);
    assert_eq!(boat.git(&["log", "-1", "--format=%s|%P"]), format!("Merge branch 'side'|{main} {tip}"));
    assert_eq!(merge(&repository, &tip, MergeKind::Merge).await, Joined::UpToDate);
    // What is not committed would be lost with it.
    boat.write("a", "work\n");
    assert_eq!(kind(repository.take_back(undo, &Control::default()).await), FailureKind::WouldOverwrite(vec![path("a")]));
    boat.git(&["checkout", "-q", "a"]);
    let again = repository.take_back(undo, &Control::default()).await.unwrap().unwrap();
    assert_eq!((boat.id("HEAD"), exists(&boat.root.join("b"))), (main.clone(), false));
    repository.take_back(again, &Control::default()).await.unwrap();
    assert_eq!(boat.id("HEAD^2"), tip);
    boat.git(&["reset", "-q", "--hard", main.as_str()]);

    done(merge(&repository, &tip, MergeKind::Squash).await);
    assert_eq!(boat.git(&["log", "-1", "--format=%P"]), main.to_string());
    assert!(boat.git(&["log", "-1", "--format=%B"]).starts_with("Squashed commit of the following:"));
    assert_eq!(merge(&repository, &tip, MergeKind::Squash).await, Joined::UpToDate);
    assert_eq!(status(&repository).await.operation, None);
}

#[tokio::test]
async fn a_conflict_is_solved_or_given_up() {
    for format in ["sha1", "sha256"] {
        let harbour = Harbour::new();
        let (boat, main, tip) = parted(&harbour, format);
        boat.write("other", "work\n");
        let repository = harbour.open(&boat).await;
        stopped_at(&merge(&repository, &tip, MergeKind::Merge).await, &["a"]);
        assert_eq!(kind(repository.go_on(None, true, &Control::default()).await), FailureKind::Conflicts(vec![path("a")]));
        let marked = repository.mark_solved(&[path("a")], false, &Control::default()).await.unwrap();
        assert_eq!(marked.marks, [path("a")]);
        boat.write("a", "half solved\n");
        let kept = repository.give_up(&Control::default()).await.unwrap().unwrap();
        assert_eq!((boat.id("HEAD"), read(&boat, "a").as_str(), read(&boat, "other").as_str()), (main.clone(), "1\nmain\n3\n", "work\n"));
        let undos = repository.undos().await.unwrap();
        assert_eq!((undos.len(), undos[0].number, undos[0].state), (1, kept, UndoState::OnlyKept));
        assert_eq!(boat.git(&["show", &format!("{}:a", kept_files(&boat, kept))]), "half solved");

        stopped_at(&merge(&repository, &tip, MergeKind::Merge).await, &["a"]);
        boat.write("a", "typed\n");
        let kept = repository.solve_with(&path("a"), Side::Theirs, &Control::default()).await.unwrap();
        assert_eq!(read(&boat, "a"), "1\nside\n3\n");
        assert_eq!(boat.git(&["show", &format!("{}:a", kept_files(&boat, kept))]), "typed");
        // Work on it went on after it was solved.
        boat.write("a", "1\nboth\n3\n");
        let undo = done(repository.go_on(None, true, &Control::default()).await.unwrap());
        assert_eq!(boat.git(&["log", "-1", "--format=%B|%P"]), format!("Merge branch 'side'\n|{main} {tip}"));
        assert_eq!((boat.git(&["show", "HEAD:a"]), read(&boat, "other").as_str()), ("1\nboth\n3".into(), "work\n"));
        boat.git(&["checkout", "-q", "other"]);
        repository.take_back(undo, &Control::default()).await.unwrap();
        assert_eq!(boat.id("HEAD"), main);
    }
}

/// The commit below a record that holds files.
fn kept_files(boat: &Boat, number: u64) -> ObjectId {
    boat.id(&format!("refs/asya-for-git/undo/{number}^1"))
}

#[tokio::test]
async fn a_side_that_deleted_the_file() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    boat.commit("One");
    boat.git(&["checkout", "-q", "-b", "side"]);
    boat.git(&["rm", "-q", "a"]);
    let tip = boat.commit("Gone");
    boat.git(&["checkout", "-q", "main"]);
    boat.write("a", "2\n");
    boat.commit("Changed");
    let repository = harbour.open(&boat).await;
    stopped_at(&merge(&repository, &tip, MergeKind::Merge).await, &["a"]);
    repository.solve_with(&path("a"), Side::Theirs, &Control::default()).await.unwrap();
    assert!(!exists(&boat.root.join("a")));
    done(repository.go_on(Some("Without it\n"), true, &Control::default()).await.unwrap());
    assert_eq!((boat.git(&["log", "-1", "--format=%s"]), boat.git(&["ls-files"])), ("Without it".into(), String::new()));
}

#[tokio::test]
async fn a_rebase_stops_goes_on_and_is_taken_back() {
    let harbour = Harbour::new();
    let (boat, main, tip) = parted(&harbour, "sha1");
    let repository = harbour.open(&boat).await;
    boat.write("other", "work\n");
    assert_eq!(kind(repository.rebase(&object(&tip), &Control::default()).await), FailureKind::WouldOverwrite(vec![path("other")]));
    boat.git(&["checkout", "-q", "other"]);
    stopped_at(&repository.rebase(&object(&tip), &Control::default()).await.unwrap(), &["a"]);
    let waiting = status(&repository).await.operation.unwrap();
    assert_eq!((waiting.kind, waiting.branch, waiting.before), (OperationKind::Rebase, Some(branch("main")), Some(main.clone())));
    // It could be another run of the app by now.
    let repository = harbour.open(&boat).await;
    boat.write("a", "1\nboth\n3\n");
    repository.mark_solved(&[path("a")], false, &Control::default()).await.unwrap();
    let undo = done(repository.go_on(None, true, &Control::default()).await.unwrap());
    assert_eq!((boat.id("HEAD^"), boat.git(&["branch", "--show-current"]).as_str()), (tip.clone(), "main"));
    repository.take_back(undo, &Control::default()).await.unwrap();
    assert_eq!((boat.id("main"), read(&boat, "a").as_str()), (main.clone(), "1\nmain\n3\n"));

    // One that began in a terminal.
    boat.try_git(&["rebase", "side"]);
    let undo = done(repository.skip(&Control::default()).await.unwrap());
    assert_eq!(boat.id("main"), tip);
    repository.take_back(undo, &Control::default()).await.unwrap();
    assert_eq!(boat.id("main"), main);
    boat.try_git(&["rebase", "side"]);
    repository.give_up(&Control::default()).await.unwrap();
    assert_eq!((boat.id("main"), status(&repository).await.operation), (main, None));
}

#[tokio::test]
async fn giving_up_writes_over_no_new_file() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    boat.commit("One");
    boat.git(&["branch", "side"]);
    boat.write("late", "main\n");
    boat.write("a", "main\n");
    boat.commit("Main");
    boat.git(&["checkout", "-q", "side"]);
    boat.write("a", "side\n");
    let tip = boat.commit("Side");
    boat.git(&["checkout", "-q", "main"]);
    let repository = harbour.open(&boat).await;
    stopped_at(&repository.rebase(&object(&tip), &Control::default()).await.unwrap(), &["a"]);
    boat.git(&["rm", "-q", "--cached", "late"]);
    boat.write("late", "mine\n");
    assert_eq!(kind(repository.give_up(&Control::default()).await), FailureKind::WouldOverwrite(vec![path("late")]));
    assert_eq!(read(&boat, "late"), "mine\n");
}

#[tokio::test]
async fn commits_are_copied_and_taken_back() {
    let harbour = Harbour::new();
    let (boat, main, tip) = apart(&harbour);
    let repository = harbour.open(&boat).await;
    let undo = done(
        repository.cherry_pick(std::slice::from_ref(&main), Some((&branch("side"), Carry::Bring)), &Control::default()).await.unwrap(),
    );
    assert_eq!(
        (boat.git(&["branch", "--show-current"]).as_str(), boat.id("HEAD^"), read(&boat, "a").as_str()),
        ("side", tip.clone(), "2\n")
    );
    let empty = repository.cherry_pick(std::slice::from_ref(&main), None, &Control::default()).await.unwrap();
    let Joined::Stopped { conflicts, why } = empty else { panic!("{empty:?}") };
    assert_eq!((conflicts, why.unwrap().kind), (Vec::new(), FailureKind::NothingToCommit));
    assert_eq!(repository.skip(&Control::default()).await.unwrap(), Joined::UpToDate);
    repository.take_back(undo, &Control::default()).await.unwrap();
    assert_eq!(boat.id("HEAD"), tip);
    let undo = done(repository.revert(std::slice::from_ref(&tip), &Control::default()).await.unwrap());
    assert!(!exists(&boat.root.join("b")));
    repository.take_back(undo, &Control::default()).await.unwrap();
    assert_eq!((boat.id("HEAD"), read(&boat, "b").as_str()), (tip, "side\n"));
}

#[tokio::test]
async fn commits_are_joined_renamed_and_put_in_another_order() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    let ids: Vec<_> = ["a", "b", "c", "d"]
        .iter()
        .map(|name| {
            boat.write(name, *name);
            boat.commit(name)
        })
        .collect();
    let repository = harbour.open(&boat).await;
    let [a, b, c, d] = &ids[..] else { panic!() };
    let steps = [Step::Pick(d.clone()), Step::Pick(b.clone()), Step::Squash(c.clone())];
    let message = text("# both");
    let undo = done(repository.rewrite(Some(a), d, &steps, Some(&message), &Control::default()).await.unwrap());
    assert_eq!(boat.git(&["log", "--format=%s"]), "# both\nd\na");
    assert_eq!(boat.git(&["show", "--name-only", "--format=", "HEAD"]), "b\nc");
    assert_eq!(boat.git(&["rev-parse", "HEAD^{tree}"]), boat.git(&["rev-parse", &format!("{d}^{{tree}}")]));
    repository.take_back(undo, &Control::default()).await.unwrap();
    assert_eq!(boat.id("HEAD"), *d);

    let all = [Step::Reword(a.clone()), Step::Pick(b.clone()), Step::Pick(c.clone()), Step::Pick(d.clone())];
    done(repository.rewrite(None, d, &all, Some(&text("first")), &Control::default()).await.unwrap());
    assert_eq!(boat.git(&["log", "--format=%s"]), "d\nc\nb\nfirst");

    // None is ever left out.
    let now = boat.id("HEAD");
    let left_out = repository.rewrite(Some(&boat.id("HEAD~2")), &now, &[Step::Pick(now.clone())], None, &Control::default()).await;
    assert_eq!((kind(left_out), boat.id("HEAD")), (FailureKind::ChangedMeanwhile, now));
}

#[tokio::test]
async fn a_rewrite_that_stops_keeps_its_message() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    let one = boat.commit("One");
    boat.write("a", "2\n");
    let two = boat.commit("Two");
    boat.write("a", "3\n");
    let three = boat.commit("Three");
    let repository = harbour.open(&boat).await;
    let steps = [Step::Reword(three.clone()), Step::Pick(two)];
    let stopped = repository.rewrite(Some(&one), &three, &steps, Some(&text("# New")), &Control::default()).await.unwrap();
    stopped_at(&stopped, &["a"]);
    repository.solve_with(&path("a"), Side::Theirs, &Control::default()).await.unwrap();
    let next = repository.go_on(None, true, &Control::default()).await.unwrap();
    stopped_at(&next, &["a"]);
    boat.write("a", "3\n2\n");
    repository.mark_solved(&[path("a")], false, &Control::default()).await.unwrap();
    let undo = done(repository.go_on(None, true, &Control::default()).await.unwrap());
    assert_eq!(boat.git(&["log", "--format=%s"]), "Two\n# New\nOne");
    repository.take_back(undo, &Control::default()).await.unwrap();
    assert_eq!(boat.id("HEAD"), three);
}

#[cfg(unix)]
#[tokio::test]
async fn a_merge_that_is_stopped_or_refused_by_a_hook() {
    let harbour = Harbour::new();
    let (boat, main, tip) = apart(&harbour);
    common::hook(&boat, "pre-merge-commit", "if [ -e wait ]; then touch waits; sleep 60; fi; echo no >&2; exit 1");
    let repository = harbour.open(&boat).await;
    let Joined::Stopped { conflicts, why } = merge(&repository, &tip, MergeKind::Merge).await else { panic!() };
    assert_eq!((conflicts, why.unwrap().kind), (Vec::new(), FailureKind::Hook("pre-merge-commit".into())));
    repository.give_up(&Control::default()).await.unwrap();
    assert_eq!((boat.id("HEAD"), exists(&boat.root.join("b"))), (main.clone(), false));

    boat.write("wait", "");
    let control = Control::default();
    let stop = async {
        while !boat.root.join("waits").exists() {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        control.cancel.cancel();
    };
    let (other, revision) = (side(), Revision::Head);
    let (ended, ()) = tokio::join!(repository.merge(&other, &tip, MergeKind::Merge, true, &control), stop);
    assert_eq!(kind(ended), FailureKind::Cancelled);
    assert_eq!((boat.id("HEAD"), status(&repository).await.operation, exists(&boat.root.join("b"))), (main, None, false));
    assert!(repository.look_ahead(&revision).await.is_ok());
}

#[tokio::test]
async fn many_solved_conflicts_push_nothing_out() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    let names: Vec<_> = (0..25).map(|number| format!("file {number:02}")).collect();
    let write = |content: &str| names.iter().for_each(|name| boat.write(name, format!("{name} {content}\n")));
    write("one");
    boat.commit("One");
    boat.git(&["checkout", "-q", "-b", "side"]);
    write("side");
    let tip = boat.commit("Side");
    boat.git(&["checkout", "-q", "main"]);
    write("main");
    boat.commit("Main");
    boat.write("own", "1\n");
    let repository = harbour.open(&boat).await;
    let before = commit(&repository, "Own", &["own"]).await.unwrap();
    merge(&repository, &tip, MergeKind::Merge).await;
    let mut numbers = Vec::new();
    for name in &names {
        boat.write(name, format!("{name} typed\n"));
        numbers.push(repository.solve_with(&path(name), Side::Theirs, &Control::default()).await.unwrap());
    }
    numbers.dedup();
    let undos = repository.undos().await.unwrap();
    let found: Vec<_> = undos.iter().map(|undo| (undo.takes, undo.state)).collect();
    let wanted = [(Takes::Solve, UndoState::OnlyKept), (Takes::Merge, UndoState::Unfinished), (Takes::Commit, UndoState::Ready)];
    assert_eq!((found, numbers), (wanted.to_vec(), vec![undos[0].number]));
    assert_eq!((undos[0].kept.len(), undos[2].number), (25, before.undo));
    // The record leads to them as they are. If it had to make a commit for each again, the last of many files would take as long as all before it.
    let parents = boat.git(&["rev-parse", &format!("refs/asya-for-git/undo/{}^@", undos[0].number)]);
    let mut kept: Vec<_> = undos[0].kept.iter().map(ToString::to_string).collect();
    kept.sort();
    assert_eq!(parents.lines().collect::<Vec<_>>(), kept);
    for (kept, name) in undos[0].kept.iter().zip(&names) {
        assert_eq!(boat.git(&["show", &format!("{kept}:{name}")]), format!("{name} typed"));
    }
    let undo = done(repository.go_on(None, true, &Control::default()).await.unwrap());
    repository.take_back(undo, &Control::default()).await.unwrap();
    assert_eq!(boat.id("HEAD"), before.id);
}

#[tokio::test]
async fn a_record_of_an_operation_that_is_over_is_not_taken_for_a_later_one() {
    let harbour = Harbour::new();
    let (boat, main, tip) = parted(&harbour, "sha1");
    let repository = harbour.open(&boat).await;
    stopped_at(&merge(&repository, &tip, MergeKind::Merge).await, &["a"]);
    boat.git(&["merge", "--abort"]);
    // It begins where the merge did.
    boat.try_git(&["rebase", "side"]);
    boat.write("a", "1\nboth\n3\n");
    repository.mark_solved(&[path("a")], false, &Control::default()).await.unwrap();
    let undo = done(repository.go_on(None, true, &Control::default()).await.unwrap());
    let found: Vec<_> = repository.undos().await.unwrap().iter().map(|undo| (undo.number, undo.takes, undo.state)).collect();
    assert_eq!(found, [(undo, Takes::Rebase, UndoState::Ready), (undo - 1, Takes::Merge, UndoState::OnlyKept)]);
    repository.take_back(undo, &Control::default()).await.unwrap();
    assert_eq!(boat.id("main"), main);
}
