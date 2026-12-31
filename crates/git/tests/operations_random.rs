//! Operations in any order, in every state they lead to: whatever they answer, no content and no commit is ever gone.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failing step of a test is a failing test")]

mod common;

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    path::Path,
};

use asya_for_git_git::{
    Carry, CommitRequest, Control, Delete, Gone, Joined, MergeKind, Part, Picked, Repository, ResetKind, Side, Step, Switch, Wanted,
};
use asya_for_git_model::{Failure, ObjectId, RefName, Revision};
use common::{Boat, Harbour, branch, contents, status, text, trash};
use proptest::prelude::*;

const FILES: [&str; 3] = ["a", "b", "-c *"];
const BRANCHES: [&str; 2] = ["main", "side"];

/// One step: which operation, and numbers that choose what it is about.
type Choice = (u8, usize, usize);

/// What is there, without the reflog, which a `gc` empties.
struct State {
    /// The contents of files: on the disk, in the trash, in the index and in every object that a ref or a stash leads to.
    contents: BTreeSet<Vec<u8>>,
    /// Every object that a ref or a stash leads to.
    objects: HashSet<String>,
    /// The commits of the branches and of what is checked out.
    commits: Vec<String>,
}

/// `known` are contents that were read before; an object never changes.
fn look(boat: &Boat, trash: &Path, known: &mut HashMap<String, Vec<u8>>) -> State {
    let lines = |text: String| text.lines().map(|line| line.split(' ').next().unwrap().to_owned()).collect::<Vec<_>>();
    let is_born = boat.try_git(&["rev-parse", "--verify", "-q", "HEAD"]).status.success();
    let head: &[&str] = if is_born { &["HEAD"] } else { &[] };
    let commits = lines(boat.git(&[&["rev-list", "--branches"], head].concat()));
    // The stashes that are not the newest stand only in a log. Each is asked for by its place.
    let stashes = boat.git(&["stash", "list", "--format=%H"]);
    let from: Vec<&str> = ["rev-list", "--objects", "--all"].into_iter().chain(stashes.lines()).collect();
    let objects: HashSet<_> = lines(boat.git(&from)).into_iter().collect();
    let only = ["--filter=object:type=blob", "--filter-provided-objects"];
    let staged = boat.git(&["ls-files", "--stage"]).lines().map(|line| line.split(' ').nth(1).unwrap().to_owned()).collect::<Vec<_>>();
    let mut contents: BTreeSet<Vec<u8>> = contents(&boat.root).into_iter().chain(contents(trash)).collect();
    for id in lines(boat.git(&[&from[..], &only].concat())).into_iter().chain(staged) {
        let read = || boat.try_git(&["cat-file", "blob", &id]).stdout;
        contents.insert(known.entry(id.clone()).or_insert_with(read).clone());
    }
    State { contents, objects, commits }
}

#[allow(clippy::too_many_lines, reason = "one arm for each operation")]
async fn step(repository: &Repository, boat: &Boat, trash: Gone<'_>, (what, one, two): Choice, count: usize) -> Result<(), Failure> {
    let control = Control::default();
    let now = status(repository).await;
    let head = now.head.commit().cloned();
    let (file, name) = (FILES[one % FILES.len()], branch(BRANCHES[two % BRANCHES.len()]));
    let ids: Vec<ObjectId> = boat.git(&["rev-list", "--branches"]).lines().map(|id| ObjectId::parse(id).unwrap()).collect();
    // Without any commit there is nothing left to choose, only something to write and to commit.
    let Some(some) = ids.get((one * 7 + two) % ids.len().max(1)).cloned() else { return Ok(()) };
    match what {
        // Work of the user, which nobody else has. It is not written over what is there already: that would be their own loss.
        0..=3 => {
            let old = std::fs::read_to_string(boat.root.join(file)).unwrap_or_default();
            boat.write(file, format!("{old}line {count}\n"));
        }
        4 => {
            boat.try_git(&["add", "--", &format!("./{file}")]);
        }
        5 | 6 => {
            let files = now.changes.iter().skip(one % 2).map(|change| Picked { file: Wanted::from(change), part: Part::Whole }).collect();
            let commit =
                CommitRequest { text: text("More"), files, seen: head, amend: two == 0, sign_off: false, hooks: true, empty: false };
            repository.commit(&commit, &control).await?;
        }
        7 => {
            let changes: Vec<_> = now.changes.iter().skip(one % 2).cloned().collect();
            repository.discard(&changes, trash, &control).await?;
        }
        8 => {
            repository
                .switch(&Switch::Branch(name), if one == 0 { Carry::Bring } else { Carry::Stash { replace: one == 1 } }, &control)
                .await?;
        }
        9 => {
            repository.stash(one == 0, &control).await?;
        }
        10 => {
            let stashes = repository.stashes().await?;
            if let Some(stash) = stashes.get(one % stashes.len().max(1)) {
                if two == 0 {
                    repository.drop_stash(&stash.commit, &control).await.map(|_| ())?
                } else {
                    repository.unstash(&stash.commit, &control).await.map(|_| ())?
                }
            }
        }
        11 => {
            let kind = [ResetKind::Soft, ResetKind::Mixed, ResetKind::Hard][one % 3];
            if let Some(head) = &head {
                repository.reset(&some, head, kind, &control).await?;
            }
        }
        12 => {
            let other = RefName::new(format!("refs/heads/{name}")).unwrap();
            let Some(seen) =
                repository.refs().await?.branches.into_iter().find(|branch| branch.reference == other).map(|branch| branch.tip)
            else {
                return Ok(());
            };
            repository.merge(&other, &seen, [MergeKind::Merge, MergeKind::Squash, MergeKind::FastForward][one % 3], true, &control).await?;
        }
        13 => {
            repository.rebase(&Revision::Ref(name.to_ref()), &control).await?;
        }
        14 => {
            if two == 0 {
                repository.revert(&[some], &control).await?
            } else {
                repository.cherry_pick(&[some], None, &control).await?
            };
        }
        15 => {
            for change in now.conflicts() {
                repository.solve_with(&change.path, if two == 0 { Side::Ours } else { Side::Theirs }, &control).await?;
            }
            repository.go_on(None, true, &control).await?;
        }
        16 => {
            repository.give_up(&control).await?;
        }
        17 => {
            if let Joined::Stopped { .. } = repository.skip(&control).await? {
                repository.give_up(&control).await?;
            }
        }
        18 | 19 => {
            let undos = repository.undos().await?;
            if let Some(undo) = undos.get(one % undos.len().max(1)) {
                repository.take_back(undo.number, &control).await?;
            }
        }
        20 => {
            if let Some(head) = &head {
                repository.undo_commit(head, &control).await?;
            }
        }
        21 => {
            repository.delete_branch(&Delete { name: name.clone(), not_merged: true, at_remote: None }, &control).await?;
            repository.create_branch(&name, None, false, &control).await?;
        }
        _ => {
            if let Some(head) = &head
                && let Ok(base) = ObjectId::parse(&boat.git(&["rev-list", "--max-parents=0", "--max-count=1", "HEAD"]))
            {
                let list = boat.git(&["rev-list", "--topo-order", head.as_str(), "--not", base.as_str()]);
                // The newest first: all of them the other way round.
                let steps: Vec<_> = list.lines().map(|id| Step::Pick(ObjectId::parse(id).unwrap())).collect();
                repository.rewrite(Some(&base), head, &steps, None, &control).await?;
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
    boat.commit("One");
    boat.git(&["branch", "side"]);
    let repository = harbour.open(&boat).await;
    let folder = harbour.path("trash");
    let to_trash = trash(folder.clone());
    let mut known = HashMap::new();
    let mut before = look(&boat, &folder, &mut known);
    for (count, choice) in choices.iter().enumerate() {
        let is_users = choice.0 <= 4;
        let answer = step(&repository, &boat, Gone::Trash(&to_trash), *choice, count).await;
        let now = look(&boat, &folder, &mut known);
        if !is_users {
            // Marks of a conflict are git's own words, and they go when it is solved.
            let has_marks = |content: &[u8]| content.windows(7).any(|part| part == b"<<<<<<<");
            let lost: Vec<_> = before.contents.difference(&now.contents).filter(|content| !has_marks(content)).collect();
            let lost: Vec<_> = lost.into_iter().map(|lost| String::from_utf8_lossy(lost)).collect();
            assert!(lost.is_empty(), "{choice:?} {answer:?} lost {lost:?}");
            let gone: Vec<_> = before.commits.iter().filter(|id| !now.objects.contains(*id)).collect();
            assert!(gone.is_empty(), "{choice:?} {answer:?} lost {gone:?}");
        }
        assert!(!boat.git_dir().join("index.lock").exists(), "{choice:?} {answer:?} left a lock");
        before = now;
    }
}

proptest! {
    // Each case starts git some hundred times. Few long ones find more than many short ones, and with so few steps no record is given up for a newer one.
    #![proptest_config(ProptestConfig { cases: 12, max_shrink_iters: 60, ..ProptestConfig::default() })]

    #[test]
    fn nothing_is_ever_lost(choices in proptest::collection::vec((0..23_u8, 0..3_usize, 0..2_usize), 4..10)) {
        tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap().block_on(run(choices));
    }
}
