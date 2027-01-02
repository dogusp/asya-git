//! The app is killed at every step of an operation, and the disk is full at every step.
//!
//! A step is a run of git that changes something. The app runs in a process of its own (this program once more, with only [`the_app`] in it), and the git it
//! is given is a script that counts the steps and starts the real one. At the chosen step the script
//! - kills the app before git begins, or right after git is done. What the app does itself between two steps is done then, or not begun;
//! - or lets git write files only up to a size that is smaller than the files here (`ulimit -f`). A write then ends in the middle with an error, as on a full
//!   disk. The app goes on and has to put things in order.
//!
//! In one more round the limit is on the app itself, and so on everything it writes and starts.
//!
//! This proves that no content gets lost when the app ends at such a place or a large file can't be written. It does not prove what a crash of the whole system
//! does to files that did not reach the disk yet, nor what happens when git itself is killed in the middle. And the limit is not in all a full disk: small
//! files, such as refs and the index, can still be written.

#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::panic, reason = "a failing step of a test is a failing test")]
#![allow(clippy::print_stdout, reason = "so the app that is killed tells the test how it ended")]

mod common;

use std::{
    collections::HashMap,
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

use asya_for_git_git::{Carry, CommitRequest, Control, Git, Gone, Install, MergeKind, Repository, ResetKind, Side, Step, Switch, Takes};
use asya_for_git_model::{Failure, ObjectId, RefName};
use common::{Boat, Harbour, State, branch, changes, chosen, look, object, open, path, read, request, status, text, trash};

const FOLDER: &str = "KILLED_FOLDER";
const WHAT: &str = "KILLED_WHAT";
/// What the app says if it was not killed.
const DONE: &str = "the operation is done";
const REFUSED: &str = "the operation is refused";
/// More steps than any operation has.
const STEPS: usize = 80;

/// Counts the runs that change something: only those that read begin with `--no-pager`. The unit of `ulimit -f` is 512 bytes in some shells and 1024 in others.
const GIT: &str = r#"#!/bin/sh
case "$1" in --no-pager) exec "$KILLED_GIT" "$@";; esac
read -r count <"$KILLED_FOLDER/count"
count=$((count + 1))
echo "$count" >"$KILLED_FOLDER/count"
if [ "$count" != "$KILLED_AT" ]; then exec "$KILLED_GIT" "$@"; fi
case "$KILLED_HOW" in
before) kill -9 "$PPID" ;;
after) "$KILLED_GIT" "$@"; kill -9 "$PPID" ;;
full) trap '' XFSZ; ulimit -f 32; exec "$KILLED_GIT" "$@" ;;
esac
"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum What {
    Amend,
    ReplaceStash,
    SwitchWithStash,
    Unstash,
    HardReset,
    TakeBackReset,
    Merge,
    SquashMerge,
    Solve,
    MarkSolved,
    TakeBackSolved,
    GiveUp,
    CherryPickElsewhere,
    Rebase,
    Rewrite,
    Discard,
    DiscardLines,
    LeftOut,
}

const ALL: [What; 18] = [
    What::Amend,
    What::ReplaceStash,
    What::SwitchWithStash,
    What::Unstash,
    What::HardReset,
    What::TakeBackReset,
    What::Merge,
    What::SquashMerge,
    What::Solve,
    What::MarkSolved,
    What::TakeBackSolved,
    What::GiveUp,
    What::CherryPickElsewhere,
    What::Rebase,
    What::Rewrite,
    What::Discard,
    What::DiscardLines,
    What::LeftOut,
];

/// 64 KB of letters in no order, so that an object of git is larger than the limit too.
fn large(name: &str) -> String {
    let mut state = name.bytes().fold(0x9E37_79B9_7F4A_7C15_u64, |state, byte| (state ^ u64::from(byte)).wrapping_mul(0x0100_0000_01B3));
    let mut text = format!("{name}\n");
    for count in 0..64 * 1024 {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        let letter = char::from(33 + u8::try_from((state >> 33) % 94).unwrap());
        text.push(if count % 100 == 99 { '\n' } else { letter });
    }
    text.push('\n');
    text
}

/// What somebody has made of the conflict so far. It still has a mark in it.
fn half_solved() -> String {
    format!("{}<<<<<<< HEAD\n", large("half solved"))
}

fn side() -> RefName {
    RefName::new("refs/heads/side").unwrap()
}

/// `main` and `side` each have commits of their own, and there is work of every kind.
async fn prepare(harbour: &Harbour, what: What) -> Boat {
    let boat = harbour.init("boat", &[]);
    for name in ["both", "work", "staged", "other"] {
        boat.write(name, large(name));
    }
    boat.commit("One");
    boat.git(&["branch", "side"]);
    boat.write("both", large("both of main"));
    boat.write("main", large("main"));
    boat.commit("Main");
    boat.git(&["checkout", "-q", "side"]);
    let fits = [What::Merge, What::SquashMerge, What::CherryPickElsewhere, What::Rebase].contains(&what);
    let changed = if fits { "other" } else { "both" };
    boat.write(changed, large("changed in side"));
    boat.write("side", large("side"));
    boat.commit("Side");
    boat.git(&["checkout", "-q", "main"]);
    boat.write(".git/info/exclude", ".env\n");
    boat.write(".env", "secret\n");
    let repository = harbour.open(&boat).await;
    let control = Control::default();
    match what {
        What::Rebase => return boat,
        What::Rewrite => {
            for name in ["second", "third"] {
                boat.write(name, large(name));
                boat.commit(name);
            }
            return boat;
        }
        What::Solve | What::MarkSolved | What::TakeBackSolved | What::GiveUp => {
            repository.merge(&side(), &boat.id("side"), MergeKind::Merge, true, &control).await.unwrap();
            boat.write("both", half_solved());
            if what == What::TakeBackSolved {
                repository.solve_with(&path("both"), Side::Theirs, &control).await.unwrap();
            }
            return boat;
        }
        What::ReplaceStash => {
            boat.write("work", large("older work"));
            repository.stash(false, &control).await.unwrap();
        }
        What::LeftOut => {
            // It is staged, and a sparse checkout keeps it off the disk.
            boat.write("out/b", large("left out"));
            boat.commit("Out");
            boat.git(&["sparse-checkout", "set", "--no-cone", "/*", "!/out/"]);
            boat.git(&["reset", "-q", "--soft", "HEAD^"]);
        }
        _ => {}
    }
    boat.write("work", format!("{}more\nand more\n", large("work")));
    if ![What::Merge, What::SquashMerge].contains(&what) {
        // Git begins no merge with something in the index.
        boat.write("staged", large("only in the index"));
        boat.git(&["add", "staged"]);
    }
    boat.write("staged", large("on the disk"));
    boat.write("new", large("new"));
    if what == What::Unstash {
        repository.stash(false, &control).await.unwrap();
    } else if what == What::TakeBackReset {
        repository.reset(&boat.id("main^"), &boat.id("main"), ResetKind::Hard, &control).await.unwrap();
    }
    boat
}

async fn act(repository: &Repository, boat: &Boat, folder: &Path, what: What) -> Result<(), Failure> {
    let control = Control::default();
    let (head, tip) = (boat.id("HEAD"), boat.id("side"));
    let to_trash = trash(folder.join("trash"));
    let gone = Gone::Trash(&to_trash);
    let carry = Carry::Stash { replace: false };
    match what {
        What::Amend => {
            let wanted = request(repository, "Other", &["staged", "new"]).await;
            repository.commit(&CommitRequest { amend: true, ..wanted }, &control).await.map(|_| ())
        }
        What::LeftOut => {
            let wanted = request(repository, "Out again", &["out/b"]).await;
            repository.commit(&wanted, &control).await.map(|_| ())
        }
        What::ReplaceStash => repository.stash(true, &control).await.map(|_| ()),
        What::SwitchWithStash => repository.switch(&Switch::Branch(branch("side")), carry, &control).await.map(|_| ()),
        What::Unstash => {
            let stash = repository.stashes().await?.remove(0).commit;
            repository.unstash(&stash, &control).await.map(|_| ())
        }
        What::HardReset => repository.reset(&boat.id("HEAD^"), &head, ResetKind::Hard, &control).await.map(|_| ()),
        What::MarkSolved => repository.mark_solved(&[path("both")], true, &control).await.map(|_| ()),
        What::TakeBackReset | What::TakeBackSolved => {
            let number = repository.undos().await?.remove(0).number;
            repository.take_back(number, &control).await.map(|_| ())
        }
        What::Merge => repository.merge(&side(), &tip, MergeKind::Merge, true, &control).await.map(|_| ()),
        What::SquashMerge => repository.merge(&side(), &tip, MergeKind::Squash, true, &control).await.map(|_| ()),
        What::Solve => repository.solve_with(&path("both"), Side::Theirs, &control).await.map(|_| ()),
        What::GiveUp => repository.give_up(&control).await.map(|_| ()),
        What::CherryPickElsewhere => repository.cherry_pick(&[head], Some((&branch("side"), carry)), &control).await.map(|_| ()),
        What::Rebase => repository.rebase(&object(&tip), &control).await.map(|_| ()),
        What::Rewrite => {
            // Another order, and two become one.
            let steps = [Step::Pick(head.clone()), Step::Pick(boat.id("HEAD~2")), Step::Squash(boat.id("HEAD^"))];
            repository.rewrite(Some(&boat.id("HEAD~3")), &head, &steps, Some(&text("Both")), &control).await.map(|_| ())
        }
        What::Discard => {
            let files = changes(repository, &["work", "staged", "new"]).await;
            let done = repository.discard(&files, gone, &control).await?;
            done.failure.map_or(Ok(()), Err)
        }
        What::DiscardLines => {
            let change = changes(repository, &["work"]).await.remove(0);
            let (diff, lines) = chosen(repository, &change, &["more"]).await;
            let done = repository.discard_lines(&diff, &lines, gone, &control).await?;
            done.failure.map_or(Ok(()), Err)
        }
    }
}

/// No test of its own: the app that the tests below start and kill. Without their word it does nothing.
#[tokio::test]
async fn the_app() {
    let (Some(folder), Ok(what)) = (env::var_os(FOLDER), env::var(WHAT)) else { return };
    let folder = Path::new(&folder);
    let what = *ALL.iter().find(|known| format!("{known:?}") == what).unwrap();
    let harbour = Harbour::at(folder);
    let boat = harbour.boat("boat");
    let git = Git::find(Install { program: Some(folder.join("git")), ..harbour.install() }).await.unwrap();
    let repository = open(&git, &boat.root).await;
    let ended = act(&repository, &boat, folder, what).await;
    println!("{}: {ended:?}", if ended.is_ok() { DONE } else { REFUSED });
}

/// Runs the app, and gives what it said and how many steps there were. Without `at` the limit is on the app itself.
fn run(harbour: &Harbour, git: &Path, what: What, at: Option<(usize, &str)>) -> (String, usize) {
    let folder = harbour.path("");
    fs::write(folder.join("count"), "0\n").unwrap();
    fs::write(folder.join("git"), GIT).unwrap();
    common::can_run(&folder.join("git"));
    let this = env::current_exe().unwrap();
    let mut command = if at.is_some() {
        Command::new(this)
    } else {
        let mut shell = Command::new("sh");
        shell.args(["-c", "trap '' XFSZ; ulimit -f 32; exec \"$0\" \"$@\""]).arg(this);
        shell
    };
    let (step, how) = at.unwrap_or((0, "never"));
    command.args(["--exact", "the_app", "--nocapture", "--test-threads=1"]);
    command.env(FOLDER, &folder).env(WHAT, format!("{what:?}")).env("KILLED_GIT", git);
    let output = command.env("KILLED_AT", step.to_string()).env("KILLED_HOW", how).output().unwrap();
    let said = String::from_utf8_lossy(&output.stdout).into_owned();
    let is_killed = output.status.code().is_none();
    let has_ended = said.contains(DONE) || said.contains(REFUSED);
    assert!(is_killed || has_ended, "{what:?} {at:?}: {said}{}", String::from_utf8_lossy(&output.stderr));
    (said, fs::read_to_string(folder.join("count")).unwrap().trim().parse().unwrap())
}

/// What an operation begins with. It is made once and laid down again for each round, in the same place, since records of the app name the folder.
struct Ready {
    harbour: Harbour,
    boat: Boat,
    git: PathBuf,
    what: What,
    before: State,
    head: ObjectId,
    files: HashMap<String, Vec<u8>>,
}

impl Ready {
    async fn new(what: What, known: &mut HashMap<String, Vec<u8>>) -> Self {
        let harbour = Harbour::new();
        let git = harbour.git().await.program().to_path_buf();
        let boat = prepare(&harbour, what).await;
        let before = look(&boat, &harbour.path("trash"), known);
        copy(&boat.root, &harbour.path("as it was"));
        Self { before, head: boat.id("HEAD"), files: files(&boat), harbour, boat, git, what }
    }

    fn again(&self) {
        let trash = self.harbour.path("trash");
        if trash.exists() {
            fs::remove_dir_all(trash).unwrap();
        }
        fs::remove_dir_all(&self.boat.root).unwrap();
        copy(&self.harbour.path("as it was"), &self.boat.root);
        // The index knows its files by more than their times, and they are new ones now.
        self.boat.try_git(&["update-index", "-q", "--refresh"]);
    }
}

/// With rights and times.
fn copy(from: &Path, to: &Path) {
    assert!(Command::new("cp").args(["-R", "-p"]).args([from, to]).status().unwrap().success());
}

/// The files that are there, by their names.
fn files(boat: &Boat) -> HashMap<String, Vec<u8>> {
    let entries = fs::read_dir(&boat.root).unwrap().map(Result::unwrap).filter(|entry| entry.file_type().unwrap().is_file());
    entries.map(|entry| (entry.file_name().into_string().unwrap(), fs::read(entry.path()).unwrap())).collect()
}

/// One round. False if the operation has no such step.
async fn round(ready: &Ready, known: &mut HashMap<String, Vec<u8>>, at: Option<(usize, &str)>) -> bool {
    ready.again();
    let Ready { harbour, boat, git, what, before, .. } = ready;
    let what = *what;
    let (said, steps) = run(harbour, git, what, at);
    let place = format!("{what:?} {at:?}: {said}");
    if at.is_some_and(|(step, _)| steps < step) {
        assert!(said.contains(DONE), "{place}");
        return false;
    }
    let now = look(boat, &harbour.path("trash"), known);
    let lost: Vec<_> = before.contents.difference(&now.contents).map(|lost| String::from_utf8_lossy(&lost[..lost.len().min(40)])).collect();
    assert!(lost.is_empty(), "{place} lost {lost:?}");
    assert!(before.commits.iter().all(|id| now.objects.contains(id)), "{place} lost a commit");
    assert_eq!(read(boat, ".env"), "secret\n", "{place}");
    if what == What::LeftOut {
        // It would count as deleted on the disk, and the next commit would take it out.
        let said = boat.git(&["status", "--porcelain", "--", "out"]);
        assert!(!said.lines().any(|line| line.chars().nth(1) == Some('D')), "{place}: {said}");
    }
    let is_whole = [What::ReplaceStash, What::SwitchWithStash, What::DiscardLines, What::Solve, What::MarkSolved, What::TakeBackSolved]
        .contains(&what);
    if at.is_none() && what == What::DiscardLines {
        // The rest of the file is too large to be written, so it must not have been begun in the place of the file.
        assert!(said.contains(REFUSED), "{place}");
    }
    if (at.is_some() || what == What::DiscardLines) && is_whole && said.contains(REFUSED) {
        // With the limit on one step the way back is free, and chosen lines need no way back. "Refused" has to mean that nothing has changed.
        let now = files(boat);
        let others: Vec<_> = now.iter().filter(|file| ready.files.get(file.0) != Some(file.1)).map(|(name, _)| name).collect();
        let gone: Vec<_> = ready.files.iter().filter(|file| now.get(file.0) != Some(file.1)).map(|(name, _)| name).collect();
        assert!(boat.id("HEAD") == ready.head && now == ready.files, "{place} left {others:?} instead of {gone:?}, at {}", boat.id("HEAD"));
    }
    // The next run of the app can work with what it finds.
    let repository = harbour.open(boat).await;
    if [What::Solve, What::TakeBackSolved, What::GiveUp].contains(&what) {
        // Whoever goes on now would commit what stands there. Somebody who marks a file with marks in it has said that it is meant so.
        let now = status(&repository).await;
        if now.operation.is_some() && !now.conflicts().any(|change| change.path == path("both")) {
            let has_marks = |text: &str| text.contains("<<<<<<<");
            assert!(!has_marks(&read(boat, "both")) && !has_marks(&boat.git(&["show", ":both"])), "{place} counts as solved");
        }
    }
    if [What::Solve, What::MarkSolved, What::TakeBackSolved].contains(&what) {
        // Wherever it ended, the file and its conflict come back, unless that is done.
        let solved = repository.undos().await.unwrap().into_iter().find(|undo| undo.takes == Takes::Solve);
        if let Some(solved) = solved {
            repository.take_back(solved.number, &Control::default()).await.unwrap_or_else(|failure| panic!("{place}: {failure:?}"));
        }
        assert_eq!(read(boat, "both"), half_solved(), "{place}");
        assert!(status(&repository).await.conflicts().any(|change| change.path == path("both")), "{place}");
    }
    if status(&repository).await.operation.is_some() {
        repository.give_up(&Control::default()).await.unwrap_or_else(|failure| panic!("{place}: {failure:?}"));
    }
    true
}

async fn at_every_step(what: What) {
    let mut known = HashMap::new();
    let ready = Ready::new(what, &mut known).await;
    for how in ["before", "after", "full"] {
        let mut step = 1;
        while round(&ready, &mut known, Some((step, how))).await {
            step += 1;
            assert!(step < STEPS, "{what:?} has more steps than any operation should");
        }
        assert!(step > 1, "{what:?} has no step, so the script was not asked");
    }
    round(&ready, &mut known, None).await;
}

macro_rules! every {
    ($($name:ident: $what:ident,)*) => {
        $(
            #[tokio::test]
            async fn $name() {
                at_every_step(What::$what).await;
            }
        )*
    };
}

every! {
    an_amend: Amend,
    a_stash_that_replaces_one: ReplaceStash,
    a_switch_with_a_stash: SwitchWithStash,
    a_stash_that_comes_back: Unstash,
    a_hard_reset: HardReset,
    a_reset_that_is_taken_back: TakeBackReset,
    a_merge: Merge,
    a_merge_into_one_commit: SquashMerge,
    a_solved_conflict: Solve,
    a_conflict_taken_as_it_stands: MarkSolved,
    a_solved_conflict_that_is_taken_back: TakeBackSolved,
    a_merge_that_is_given_up: GiveUp,
    commits_copied_to_another_branch: CherryPickElsewhere,
    a_rebase: Rebase,
    commits_in_another_order_and_joined: Rewrite,
    discarded_files: Discard,
    discarded_lines: DiscardLines,
    a_commit_of_a_file_that_is_left_out: LeftOut,
}
