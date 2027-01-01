//! Operations in any order, in every state they lead to: whatever they answer, no content and no commit is ever gone.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failing step of a test is a failing test")]

mod common;

use std::{
    collections::{BTreeSet, HashMap},
    fs,
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use asya_for_git_git::{
    Carry, CommitRequest, Compared, Control, Delete, DiffOptions, Gone, Joined, MergeKind, Part, Picked, Repository, ResetKind, Side, Step,
    Switch, Wanted,
};
use asya_for_git_model::{ChangeKind, Failure, ObjectId, RefName, Revision, Tracking};
use common::{Boat, Harbour, branch, chosen, contents, look, status, text, trash};
use proptest::{
    prelude::*,
    test_runner::{RngAlgorithm, TestRng, TestRunner},
};

const FILES: [&str; 3] = ["a", "b", if cfg!(windows) { "-c [ab]" } else { "-c *" }];
const BRANCHES: [&str; 2] = ["main", "side"];

/// One step: which operation, numbers that choose what it is about, and after how many times seven milliseconds it is stopped, if at all.
type Choice = (u8, usize, usize, Option<u8>);
/// The steps of the user, who may do what they like with their own files. All others are ours.
const USERS: [u8; 15] = [0, 1, 2, 3, 4, 23, 24, 25, 26, 27, 28, 29, 33, 34, 35];

/// Whatever stands there goes: a file, a link or a folder. That is the user's own doing.
fn clear(place: &Path) {
    match place.symlink_metadata() {
        Ok(found) if found.is_dir() => fs::remove_dir_all(place).unwrap(),
        Ok(_) => fs::remove_file(place).unwrap(),
        Err(_) => {}
    }
}

#[allow(clippy::too_many_lines, reason = "one arm for each operation")]
async fn step(
    repository: &Repository,
    boat: &Boat,
    trash: Gone<'_>,
    (what, one, two, _): Choice,
    count: usize,
    control: &Control,
) -> Result<(), Failure> {
    let now = status(repository).await;
    let head = now.head.commit().cloned();
    let (file, name) = (FILES[one % FILES.len()], branch(BRANCHES[two % BRANCHES.len()]));
    let ids: Vec<ObjectId> = boat.git(&["rev-list", "--branches"]).lines().map(|id| ObjectId::parse(id).unwrap()).collect();
    // Without any commit there is nothing left to choose, only something to write and to commit.
    let Some(some) = ids.get((one * 7 + two) % ids.len().max(1)).cloned() else { return Ok(()) };
    match what {
        // Work of the user, which nobody else has. It is not written over what is there already: that would be their own loss.
        0..=3 => {
            // In a folder that took its place there are other files.
            let file = if boat.root.join(file).is_dir() { format!("{file}/new") } else { file.to_owned() };
            let old = fs::read_to_string(boat.root.join(&file)).unwrap_or_default();
            boat.write(&file, format!("{old}line {count}\n"));
        }
        4 => {
            boat.try_git(&["add", "--", &format!("./{file}")]);
        }
        // Ignored files, of which some are tracked all the same, or were once.
        23 | 24 => {
            clear(&boat.root.join(".env"));
            boat.write(".env", format!("secret {count}\n"));
            if two == 0 {
                boat.try_git(&["add", "--force", "--", ".env"]);
            }
        }
        25 => {
            boat.try_git(&["rm", "-q", "-r", "--cached", "--", if two == 0 { ".env" } else { "a" }]);
        }
        26 => {
            clear(&boat.root.join(file));
            boat.write(&format!("{file}/.env"), format!("deep secret {count}\n"));
            boat.write(&format!("{file}/new"), format!("new {count}\n"));
        }
        27 => {
            clear(&boat.root.join(file));
            #[cfg(unix)]
            std::os::unix::fs::symlink(format!("nowhere {count}"), boat.root.join(file)).unwrap();
        }
        28 => {
            boat.try_git(&["add", "--intent-to-add", "--", &format!("./{file}")]);
        }
        29 => {
            clear(&boat.root.join(file));
        }
        30 => {
            let Some(change) = now.changes.iter().find(|change| change.path == common::path(file)) else { return Ok(()) };
            if (change.kind, change.tracking) == (ChangeKind::Modified, Tracking::Tracked) {
                // One that was only taken out of the index is changed too, and no line of it differs.
                if repository.diff(&Compared::WorkingTree, &Wanted::from(change), &DiffOptions::default()).await?.is_empty() {
                    return Ok(());
                }
                let last = format!("line {}", count.saturating_sub(1 + two));
                let (diff, lines) = chosen(repository, change, &[&last]).await;
                repository.discard_lines(&diff, &lines, trash, control).await?;
            }
        }
        31 => {
            repository.unstage(&[common::path(file)], control).await?;
        }
        // A submodule at one of its commits, and a folder that a sparse checkout leaves out.
        33 => {
            boat.try_git(&["-C", "part", "checkout", "-q", if two == 0 { "main" } else { "main^" }]);
        }
        34 => {
            let whole = ["sparse-checkout", "disable"];
            let less = ["sparse-checkout", "set", "--no-cone", "/*", "!/out/"];
            boat.try_git(if two == 0 { &less[..] } else { &whole });
        }
        35 => {
            if boat.root.join("out/c").is_file() {
                let old = fs::read_to_string(boat.root.join("out/c")).unwrap();
                boat.write("out/c", format!("{old}line {count}\n"));
            }
        }
        5 | 6 => {
            let files = now.changes.iter().skip(one % 2).map(|change| Picked { file: Wanted::from(change), part: Part::Whole }).collect();
            let on = now.head.branch().cloned();
            let commit = CommitRequest {
                text: text("More"),
                files,
                looked: None,
                on,
                seen: head,
                amend: two == 0,
                sign_off: false,
                hooks: true,
                empty: false,
            };
            repository.commit(&commit, control).await?;
        }
        7 => {
            // One with a submodule in it is refused as a whole, and `out/c` is never to be deleted.
            let changes: Vec<_> = now
                .changes
                .iter()
                .filter(|change| {
                    change.submodule.is_none() && (change.path != common::path("out/c") || change.kind == ChangeKind::Modified)
                })
                .skip(one % 2)
                .cloned()
                .collect();
            repository.discard(&changes, trash, control).await?;
        }
        8 => {
            repository
                .switch(&Switch::Branch(name), if one == 0 { Carry::Bring } else { Carry::Stash { replace: one == 1 } }, control)
                .await?;
        }
        9 => {
            repository.stash(one == 0, control).await?;
        }
        10 => {
            let stashes = repository.stashes().await?;
            if let Some(stash) = stashes.get(one % stashes.len().max(1)) {
                if two == 0 {
                    repository.drop_stash(&stash.commit, control).await.map(|_| ())?;
                } else {
                    repository.unstash(&stash.commit, control).await.map(|_| ())?;
                }
            }
        }
        11 => {
            let kind = [ResetKind::Soft, ResetKind::Mixed, ResetKind::Hard][one % 3];
            if let Some(head) = &head {
                repository.reset(&some, head, kind, control).await?;
            }
        }
        12 => {
            let other = RefName::new(format!("refs/heads/{name}")).unwrap();
            let Some(seen) =
                repository.refs().await?.branches.into_iter().find(|branch| branch.reference == other).map(|branch| branch.tip)
            else {
                return Ok(());
            };
            repository.merge(&other, &seen, [MergeKind::Merge, MergeKind::Squash, MergeKind::FastForward][one % 3], true, control).await?;
        }
        13 => {
            repository.rebase(&Revision::Ref(name.to_ref()), control).await?;
        }
        14 => {
            if two == 0 {
                if boat.git(&["rev-list", "--max-parents=0", "--branches"]).contains(some.as_str()) {
                    // The way back of a first commit deletes everything, also what the check below looks for.
                    return Ok(());
                }
                repository.revert(&[some], control).await?
            } else {
                repository.cherry_pick(&[some], None, control).await?
            };
        }
        15 => {
            for change in now.conflicts() {
                repository.solve_with(&change.path, if two == 0 { Side::Ours } else { Side::Theirs }, control).await?;
            }
            repository.go_on(None, true, control).await?;
        }
        // Solved, and then not.
        36 => {
            let conflicts: Vec<_> = now.conflicts().map(|change| change.path.clone()).collect();
            let before = boat.git(&["ls-files", "--unmerged"]);
            let mut number = None;
            for file in &conflicts {
                number = match one {
                    0 => repository.solve_with(file, if two == 0 { Side::Ours } else { Side::Theirs }, control).await.map(Some)?,
                    _ => repository.mark_solved(std::slice::from_ref(file), true, control).await?.undo,
                };
            }
            if let Some(number) = number {
                for _ in &conflicts {
                    repository.take_back(number, control).await?;
                }
                assert_eq!(boat.git(&["ls-files", "--unmerged"]), before);
            }
        }
        16 => {
            repository.give_up(control).await?;
        }
        17 => {
            if let Joined::Stopped { .. } = repository.skip(control).await? {
                repository.give_up(control).await?;
            }
        }
        18 | 19 => {
            let undos = repository.undos().await?;
            if let Some(undo) = undos.get(one % undos.len().max(1)) {
                repository.take_back(undo.number, control).await?;
            }
        }
        20 => {
            if let Some(head) = &head {
                repository.undo_commit(now.head.branch(), head, control).await?;
            }
        }
        21 => {
            repository.delete_branch(&Delete { name: name.clone(), not_merged: true, at_remote: None }, control).await?;
            repository.create_branch(&name, None, false, control).await?;
        }
        _ => {
            if let Some(head) = &head
                && let Ok(base) = ObjectId::parse(&boat.git(&["rev-list", "--max-parents=0", "--max-count=1", "HEAD"]))
            {
                let list = boat.git(&["rev-list", "--topo-order", head.as_str(), "--not", base.as_str()]);
                // The newest first: all of them the other way round.
                let steps: Vec<_> = list.lines().map(|id| Step::Pick(ObjectId::parse(id).unwrap())).collect();
                repository.rewrite(Some(&base), head, &steps, None, control).await?;
            }
        }
    }
    Ok(())
}

async fn run(choices: Vec<Choice>) {
    let harbour = Harbour::new();
    let boat = harbour.init("boat", &[]);
    for file in FILES {
        boat.write(file, format!("{file}\n1\n2\n3\n"));
    }
    boat.write("out/c", "out\n");
    let part = harbour.init("part", &[]);
    part.commit("One of the part");
    part.commit("Two of the part");
    boat.git(&["submodule", "add", "-q", part.root.to_str().unwrap(), "part"]);
    boat.commit("One");
    boat.git(&["branch", "side"]);
    boat.write(".git/info/exclude", ".env\n");
    let repository = harbour.open(&boat).await;
    let folder = harbour.path("trash");
    let to_trash = trash(folder.clone());
    let mut known = HashMap::new();
    let mut before = look(&boat, &folder, &mut known);
    // What git wrote into the files for a conflict. It goes when that is solved; if the user has worked on it, it is another content.
    let mut marked = BTreeSet::new();
    for (count, choice) in choices.iter().enumerate() {
        let is_users = USERS.contains(&choice.0);
        let control = Control::default();
        let stop = async {
            if let Some(times) = choice.3 {
                tokio::time::sleep(Duration::from_millis(u64::from(times) * 7)).await;
                control.cancel.cancel();
            }
        };
        let (answer, ()) = tokio::join!(step(&repository, &boat, Gone::Trash(&to_trash), *choice, count, &control), stop);
        let now = look(&boat, &folder, &mut known);
        if !is_users {
            let has_marks = |content: &[u8]| content.windows(7).any(|part| part == b"<<<<<<<");
            marked.extend(contents(&boat.root).into_iter().filter(|content| has_marks(content) && !before.contents.contains(content)));
            let lost: Vec<_> = before.contents.difference(&now.contents).filter(|content| !marked.contains(*content)).collect();
            let lost: Vec<_> = lost.into_iter().map(|lost| String::from_utf8_lossy(lost)).collect();
            assert!(lost.is_empty(), "{choice:?} {answer:?} lost {lost:?}");
            let gone: Vec<_> = before.commits.iter().filter(|id| !now.objects.contains(*id)).collect();
            assert!(gone.is_empty(), "{choice:?} {answer:?} lost {gone:?}");
        }
        // Nobody ever deletes these two. So no commit is without them, wherever they stand on the disk.
        let there =
            boat.git(&["log", "--branches", "--format=", "--diff-filter=D", "--name-only", "--no-renames", "-m", "--", "part", "out/c"]);
        assert!(there.is_empty(), "{choice:?} {answer:?} took out {there}");
        assert!(!boat.git_dir().join("index.lock").exists(), "{choice:?} {answer:?} left a lock");
        before = now;
    }
}

fn choice() -> impl Strategy<Value = Choice> {
    (0..37_u8, 0..3_usize, 0..2_usize, proptest::option::weighted(0.2, 0..20_u8))
}

/// Chance decides, but each run says with what it began: `ASYA_TEST_SEED` with that number makes the same steps again.
#[test]
fn nothing_is_ever_lost() {
    let given = std::env::var("ASYA_TEST_SEED").ok().map(|seed| seed.parse::<u64>().unwrap());
    let now = || u64::try_from(SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos() % u128::from(u64::MAX)).unwrap();
    let seed = given.unwrap_or_else(now);
    let mut bytes = [0; 32];
    bytes[..8].copy_from_slice(&seed.to_le_bytes());
    // Each case starts git some hundred times. Few long ones find more than many short ones, and with so few steps no record is given up for a newer one.
    let config = ProptestConfig { cases: 12, max_shrink_iters: 60, failure_persistence: None, ..ProptestConfig::default() };
    let mut runner = TestRunner::new_with_rng(config, TestRng::from_seed(RngAlgorithm::ChaCha, &bytes));
    let ended = runner.run(&proptest::collection::vec(choice(), 5..12), |choices| {
        tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap().block_on(run(choices));
        Ok(())
    });
    if let Err(error) = ended {
        panic!("ASYA_TEST_SEED={seed}\n{error}");
    }
}
