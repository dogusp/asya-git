//! Merges, rebases, copies and reverts, with their conflicts, and commits that are made again.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failing step of a test is a failing test")]

mod common;

use std::fs;

use asya_for_git_git::{Carry, Control, Joined, MergeKind, MergePreview, Repository, Side, Step, Takes, UndoState};
#[cfg(unix)]
use asya_for_git_model::Revision;
use asya_for_git_model::{FailureKind, ObjectId, OperationKind, RefName};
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

#[allow(clippy::needless_pass_by_value, reason = "it takes what an operation gives")]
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
    fs::remove_file(boat.root.join("b")).unwrap();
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
        assert_eq!(kept_of_a(&boat, &repository, kept).await, "half solved");

        stopped_at(&merge(&repository, &tip, MergeKind::Merge).await, &["a"]);
        boat.write("a", "typed\n");
        let kept = repository.solve_with(&path("a"), Side::Theirs, &Control::default()).await.unwrap();
        assert_eq!(read(&boat, "a"), "1\nside\n3\n");
        assert_eq!(kept_of_a(&boat, &repository, kept).await, "typed");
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

/// What an operation kept of the file `a`.
async fn kept_of_a(boat: &Boat, repository: &Repository, number: u64) -> String {
    kept_of("a", boat, repository, number).await
}

async fn kept_of(name: &str, boat: &Boat, repository: &Repository, number: u64) -> String {
    let kept = repository.kept(number).await.unwrap();
    let file = kept.files.iter().find(|file| file.path == path(name)).unwrap();
    boat.git(&["cat-file", "blob", file.object.as_str()])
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
    let wanted = [(Takes::Solve, UndoState::Ready), (Takes::Merge, UndoState::Unfinished), (Takes::Commit, UndoState::Ready)];
    assert_eq!((found, numbers), (wanted.to_vec(), vec![undos[0].number]));
    assert_eq!((undos[0].kept.len(), undos[2].number), (25, before.undo));
    // The record leads to them as they are. If it had to make a commit for each again, the last of many files would take as long as all before it.
    let parents = boat.git(&["rev-parse", &format!("refs/asya-for-git/undo/{}^@", undos[0].number)]);
    let parents: Vec<_> = parents.lines().collect();
    // One with each file and one with the stages of its conflict.
    assert_eq!(parents.len(), 50);
    assert!(undos[0].kept.iter().all(|kept| parents.contains(&kept.as_str())));
    for (kept, name) in undos[0].kept.iter().zip(&names) {
        assert_eq!(boat.git(&["show", &format!("{kept}:{name}")]), format!("{name} typed"));
    }
    let undo = done(repository.go_on(None, true, &Control::default()).await.unwrap());
    // The solutions are newer than the merge, and they do not stand before it.
    let undos = repository.undos().await.unwrap();
    assert_eq!(undos.iter().find(|undo| undo.state == UndoState::Ready).unwrap().number, undo);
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
    let wanted = [
        (undo, Takes::Rebase, UndoState::Ready),
        (undo - 1, Takes::Solve, UndoState::OnlyKept),
        (undo - 2, Takes::Merge, UndoState::OnlyKept),
    ];
    assert_eq!(found, wanted);
    repository.take_back(undo, &Control::default()).await.unwrap();
    assert_eq!(boat.id("main"), main);
}

/// What git says of the conflicts: modes, objects and stages.
fn stages(boat: &Boat) -> String {
    boat.git(&["ls-files", "--unmerged"])
}

/// Conflicts of every kind: changed twice, deleted by one, added by both, and with other rights.
fn of_every_kind(harbour: &Harbour) -> (Boat, ObjectId) {
    let boat = harbour.init("a", &[]);
    for name in ["both", "ours gone", "theirs gone", "run"] {
        boat.write(name, format!("{name}\n"));
    }
    boat.commit("One");
    boat.git(&["checkout", "-q", "-b", "side"]);
    for name in ["both", "ours gone", "new", "run"] {
        boat.write(name, format!("{name} side\n"));
    }
    boat.git(&["rm", "-q", "theirs gone"]);
    boat.git(&["add", "."]);
    boat.git(&["update-index", "--chmod=+x", "run"]);
    boat.git(&["commit", "-q", "-m", "Side"]);
    let tip = boat.id("HEAD");
    boat.git(&["checkout", "-q", "-f", "main"]);
    for name in ["both", "theirs gone", "new", "run"] {
        boat.write(name, format!("{name} main\n"));
    }
    boat.git(&["rm", "-q", "ours gone"]);
    boat.commit("Main");
    (boat, tip)
}

#[tokio::test]
async fn solved_conflicts_come_back_one_after_the_other() {
    let harbour = Harbour::new();
    let (boat, tip) = of_every_kind(&harbour);
    let repository = harbour.open(&boat).await;
    let control = Control::default();
    let names = ["both", "new", "ours gone", "run", "theirs gone"];
    stopped_at(&merge(&repository, &tip, MergeKind::Merge).await, &names);
    boat.write("both", "typed\n");
    fs::remove_file(boat.root.join("new")).unwrap();
    let look = || (stages(&boat), names.map(|name| fs::read(boat.root.join(name)).ok()));
    for side in [Side::Ours, Side::Theirs] {
        let mut looks = vec![look()];
        let mut number = 0;
        for name in names {
            number = repository.solve_with(&path(name), side, &control).await.unwrap();
            looks.push(look());
        }
        assert_eq!(looks.pop().unwrap().0, "", "nothing is in conflict any more");
        // It could be another run of the app by now.
        let repository = harbour.open(&boat).await;
        while let Some(before) = looks.pop() {
            assert_eq!(repository.take_back(number, &control).await.unwrap(), None);
            assert_eq!(look(), before, "{side:?}");
        }
        assert_eq!(kind(repository.take_back(number, &control).await), FailureKind::ChangedMeanwhile);
    }
    // Together solved, together back.
    let before = look();
    let files = names.map(path);
    let number = repository.mark_solved(&files, true, &control).await.unwrap().undo.unwrap();
    boat.write("both", "typed after it\n");
    repository.take_back(number, &control).await.unwrap();
    assert_eq!(stages(&boat), before.0);
    assert_eq!(read(&boat, "both"), "typed after it\n");
}

#[tokio::test]
async fn work_after_a_solution_is_not_written_over() {
    let harbour = Harbour::new();
    let (boat, _, tip) = parted(&harbour, "sha1");
    let repository = harbour.open(&boat).await;
    let control = Control::default();
    stopped_at(&merge(&repository, &tip, MergeKind::Merge).await, &["a"]);
    boat.write("a", "typed\n");
    let number = repository.solve_with(&path("a"), Side::Theirs, &control).await.unwrap();
    boat.write("a", "newer\n");
    assert_eq!(kind(repository.take_back(number, &control).await), FailureKind::WouldOverwrite(vec![path("a")]));
    assert_eq!((read(&boat, "a").as_str(), stages(&boat)), ("newer\n", String::new()));
    // Also if it was staged in a terminal.
    boat.git(&["add", "a"]);
    assert_eq!(kind(repository.take_back(number, &control).await), FailureKind::ChangedMeanwhile);
    boat.write("a", "1\nside\n3\n");
    boat.git(&["add", "a"]);
    repository.take_back(number, &control).await.unwrap();
    assert_eq!(read(&boat, "a"), "typed\n");
    assert_ne!(stages(&boat), "");
}

#[tokio::test]
async fn a_solution_of_a_step_that_is_over_is_only_looked_at() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    boat.commit("One");
    boat.git(&["branch", "side"]);
    boat.write("a", "2\n");
    boat.commit("Two");
    boat.write("a", "3\n");
    boat.commit("Three");
    boat.git(&["checkout", "-q", "side"]);
    boat.write("a", "side\n");
    let tip = boat.commit("Side");
    boat.git(&["checkout", "-q", "main"]);
    let repository = harbour.open(&boat).await;
    let control = Control::default();
    stopped_at(&repository.rebase(&object(&tip), &control).await.unwrap(), &["a"]);
    boat.write("a", "first\n");
    let number = repository.solve_with(&path("a"), Side::Theirs, &control).await.unwrap();
    boat.write("a", "mixed\n");
    stopped_at(&repository.go_on(None, true, &control).await.unwrap(), &["a"]);
    let marks = read(&boat, "a");
    assert_eq!(kind(repository.take_back(number, &control).await), FailureKind::ChangedMeanwhile);
    assert_eq!(read(&boat, "a"), marks);
    let undo = repository.undos().await.unwrap().into_iter().find(|undo| undo.number == number).unwrap();
    assert_eq!(undo.state, UndoState::OnlyKept);
    assert_eq!(boat.git(&["show", &format!("{}:a", undo.kept[0])]), "first");
    // One of this step comes back, and then there is none of it left.
    boat.write("a", "second\n");
    let number = repository.solve_with(&path("a"), Side::Ours, &control).await.unwrap();
    repository.take_back(number, &control).await.unwrap();
    assert_eq!(read(&boat, "a"), "second\n");
    assert_eq!(kind(repository.take_back(number, &control).await), FailureKind::ChangedMeanwhile);
}

#[cfg(unix)]
#[tokio::test]
async fn links_come_back_as_links() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    let link = |to: &str| {
        let place = boat.root.join("link");
        let _ = fs::remove_file(&place);
        std::os::unix::fs::symlink(to, place).unwrap();
    };
    link("one");
    boat.commit("One");
    boat.git(&["checkout", "-q", "-b", "side"]);
    link("side");
    let tip = boat.commit("Side");
    boat.git(&["checkout", "-q", "main"]);
    link("main");
    boat.commit("Main");
    let repository = harbour.open(&boat).await;
    stopped_at(&merge(&repository, &tip, MergeKind::Merge).await, &["link"]);
    link("mine");
    let before = stages(&boat);
    let number = repository.solve_with(&path("link"), Side::Theirs, &Control::default()).await.unwrap();
    let leads = || fs::read_link(boat.root.join("link")).unwrap();
    assert_eq!(leads(), std::path::Path::new("side"));
    repository.take_back(number, &Control::default()).await.unwrap();
    assert_eq!((leads().as_path(), stages(&boat)), (std::path::Path::new("mine"), before));
}

#[tokio::test]
async fn solutions_of_two_merges_are_two_records() {
    let harbour = Harbour::new();
    let (boat, _, tip) = parted(&harbour, "sha1");
    boat.git(&["checkout", "-q", "-b", "third", "main~1"]);
    boat.write("a", "1\nthird\n3\n");
    boat.commit("Third");
    boat.git(&["checkout", "-q", "main"]);
    let repository = harbour.open(&boat).await;
    let control = Control::default();
    stopped_at(&merge(&repository, &tip, MergeKind::Merge).await, &["a"]);
    let first = repository.solve_with(&path("a"), Side::Theirs, &control).await.unwrap();
    // The rest happens in a terminal.
    boat.git(&["commit", "-q", "--no-edit"]);
    assert!(!boat.try_git(&["merge", "-q", "third"]).status.success());
    let before = (stages(&boat), read(&boat, "a"));
    let second = repository.solve_with(&path("a"), Side::Theirs, &control).await.unwrap();
    let state = |undos: &[asya_for_git_git::Undo], number| undos.iter().find(|undo| undo.number == number).unwrap().state;
    let undos = repository.undos().await.unwrap();
    assert_eq!((state(&undos, first), state(&undos, second)), (UndoState::OnlyKept, UndoState::Ready));
    repository.take_back(second, &control).await.unwrap();
    assert_eq!((stages(&boat), read(&boat, "a")), before);
}

#[cfg(unix)]
#[tokio::test]
async fn a_file_that_can_not_be_written_stays_in_conflict() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("shut/a", "1\n");
    boat.commit("One");
    boat.git(&["checkout", "-q", "-b", "side"]);
    boat.write("shut/a", "side\n");
    let tip = boat.commit("Side");
    boat.git(&["checkout", "-q", "main"]);
    boat.write("shut/a", "main\n");
    boat.commit("Main");
    let repository = harbour.open(&boat).await;
    let control = Control::default();
    stopped_at(&merge(&repository, &tip, MergeKind::Merge).await, &["shut/a"]);
    let before = (stages(&boat), read(&boat, "shut/a"));
    {
        let Some(_shut) = common::shut(&boat.root.join("shut")) else { return };
        let refused = repository.solve_with(&path("shut/a"), Side::Theirs, &control).await;
        assert!(matches!(kind(refused), FailureKind::AccessDenied(_)));
    }
    assert_eq!((stages(&boat), read(&boat, "shut/a")), before);
    assert!(repository.undos().await.unwrap().iter().all(|undo| undo.takes != Takes::Solve));
    // On the way back the conflict is there before the file.
    let number = repository.solve_with(&path("shut/a"), Side::Theirs, &control).await.unwrap();
    {
        let Some(_shut) = common::shut(&boat.root.join("shut")) else { return };
        assert!(matches!(kind(repository.take_back(number, &control).await), FailureKind::AccessDenied(_)));
        assert_eq!((stages(&boat), read(&boat, "shut/a").as_str()), (before.0.clone(), "side\n"));
    }
    repository.take_back(number, &control).await.unwrap();
    assert_eq!((stages(&boat), read(&boat, "shut/a")), before);
}

/// `aux.c` is a device on Windows. These stand in the index as a merge in a repository from another system leaves them there, one line for each: a content and a stage.
#[cfg(windows)]
fn put_a_name_that_can_not_be(boat: &Boat, entries: &[(&str, u8)]) {
    boat.git(&["config", "core.protectNTFS", "false"]);
    let lines: Vec<String> = entries.iter().map(|(of, stage)| format!(r"100644 {} {stage}\taux.c\n", boat.id(of))).collect();
    let lines = lines.concat();
    let put = format!("alias.put=!printf '{lines}' | git update-index --index-info");
    boat.git(&["-c", &put, "put"]);
}

#[cfg(windows)]
#[tokio::test]
async fn a_staged_name_that_windows_can_not_have_goes_on_and_is_kept() {
    let harbour = Harbour::new();
    let (boat, main, tip) = apart(&harbour);
    let repository = harbour.open(&boat).await;
    let control = Control::default();
    let staged = boat.git(&["show", "HEAD:a"]);
    for goes_on in [false, true] {
        boat.git(&["merge", "-q", "--no-commit", "--no-ff", "side"]);
        put_a_name_that_can_not_be(&boat, &[("HEAD:a", 0)]);
        if goes_on {
            done(repository.go_on(None, true, &control).await.unwrap());
            assert_eq!(boat.git(&["log", "-1", "--format=%P"]), format!("{main} {tip}"));
            assert_eq!(boat.git(&["show", "HEAD:aux.c"]), staged);
        } else {
            let kept = repository.give_up(&control).await.unwrap().unwrap();
            assert_eq!(kept_of("aux.c", &boat, &repository, kept).await, staged);
            assert_eq!((boat.id("HEAD"), boat.git(&["ls-files"]).as_str()), (main.clone(), "a"));
            assert_eq!(status(&repository).await.operation, None);
        }
    }
}

#[cfg(windows)]
#[tokio::test]
async fn a_name_that_windows_can_not_have_is_solved_by_a_side_or_given_up() {
    let harbour = Harbour::new();
    let (boat, main, tip) = parted(&harbour, "sha1");
    let repository = harbour.open(&boat).await;
    let control = Control::default();
    let aux = [path("aux.c")];
    for goes_on in [false, true] {
        stopped_at(&merge(&repository, &tip, MergeKind::Merge).await, &["a"]);
        put_a_name_that_can_not_be(&boat, &[("HEAD:other", 1), ("HEAD:a", 2), ("side:a", 3)]);
        if !goes_on {
            let kept = repository.give_up(&control).await.unwrap().unwrap();
            assert_eq!(kept_of("aux.c", &boat, &repository, kept).await, boat.git(&["show", "HEAD:a"]), "what the branch had");
            assert_eq!((boat.id("HEAD"), stages(&boat).as_str(), status(&repository).await.operation), (main.clone(), "", None));
            continue;
        }
        // The disk says nothing of it, so there is nothing to take as it stands.
        let solved = repository.mark_solved(&aux, true, &control).await.unwrap();
        assert_eq!((solved.not_here.as_slice(), solved.undo), (&aux[..], None));
        let before = stages(&boat);
        for side in [Side::Ours, Side::Theirs] {
            let undo = repository.solve_with(&aux[0], side, &control).await.unwrap();
            let of = if side == Side::Ours { "HEAD:a" } else { "side:a" };
            assert_eq!(boat.id(":aux.c"), boat.id(of));
            repository.take_back(undo, &control).await.unwrap();
            assert_eq!(stages(&boat), before);
        }
        repository.solve_with(&aux[0], Side::Theirs, &control).await.unwrap();
        repository.solve_with(&path("a"), Side::Ours, &control).await.unwrap();
        done(repository.go_on(None, true, &control).await.unwrap());
        assert_eq!((boat.id("HEAD:aux.c"), boat.id("HEAD^2")), (boat.id("side:a"), tip.clone()));
    }
}

#[cfg(windows)]
#[tokio::test]
async fn a_commit_with_a_name_that_windows_can_not_have_is_left_out() {
    let harbour = Harbour::new();
    let (boat, main, tip) = parted(&harbour, "sha1");
    let repository = harbour.open(&boat).await;
    for conflict in [false, true] {
        let stopped = repository.cherry_pick(std::slice::from_ref(&tip), None, &Control::default()).await.unwrap();
        stopped_at(&stopped, &["a"]);
        let all = [("HEAD:other", 1), ("HEAD:a", 2), ("side:a", 3)];
        put_a_name_that_can_not_be(&boat, if conflict { &all } else { &[("HEAD:a", 0)] });
        repository.skip(&Control::default()).await.unwrap();
        assert_eq!((boat.id("HEAD"), boat.git(&["ls-files"]).as_str()), (main.clone(), "a\nother"));
        assert_eq!(status(&repository).await.operation, None);
        let kept = repository.undos().await.unwrap().into_iter().find(|undo| undo.takes == Takes::Abort).unwrap();
        assert_eq!(kept_of("aux.c", &boat, &repository, kept.number).await, boat.git(&["show", "HEAD:a"]));
    }
}
