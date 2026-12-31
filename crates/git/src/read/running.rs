//! What is going on in a repository and waits for the user: a merge, a rebase and the like, whoever began it.
//!
//! No command tells this in a form for programs, so the notes Git keeps for itself are read, as `git status` and every prompt do
//! (gitrepository-layout(5), `wt-status.c`). They are only read, never written.

use std::{collections::BTreeMap, fs::File, io::Read as _, path::Path};

use asya_for_git_model::{BranchName, Failure, FailureKind, Head, ObjectId, Operation, OperationKind, RefName};

use crate::{Repository, bytes};

/// The files that are looked at, below the folder of the worktree.
const NOTES: &[&str] = &[
    "rebase-merge/head-name",
    "rebase-merge/onto",
    "rebase-merge/orig-head",
    "rebase-merge/msgnum",
    "rebase-merge/end",
    "rebase-apply/applying",
    "rebase-apply/head-name",
    "rebase-apply/onto",
    "rebase-apply/orig-head",
    "rebase-apply/next",
    "rebase-apply/last",
    "sequencer/todo",
    "sequencer/head",
    "MERGE_HEAD",
    "CHERRY_PICK_HEAD",
    "REVERT_HEAD",
    "SQUASH_MSG",
    "BISECT_LOG",
    "BISECT_START",
];
/// Folders that already mean something when nothing is in them yet.
const FOLDERS: &[&str] = &["rebase-merge", "rebase-apply"];
/// Refs that a repository with reftables keeps there and not in files.
const REFS: &[&str] = &["CHERRY_PICK_HEAD", "REVERT_HEAD"];
/// Only the first lines matter.
const NOTE_MAX: u64 = 64 * 1024;

type Notes = BTreeMap<&'static str, Vec<u8>>;

impl Repository {
    /// What waits for the user. `head` is what is checked out.
    pub(super) async fn running(&self, head: &Head) -> Result<Option<Operation>, Failure> {
        let layout = self.layout().clone();
        let notes = tokio::task::spawn_blocking(move || {
            let tables = layout.common_dir.join("reftable").is_dir();
            (read_notes(&layout.git_dir), tables)
        });
        let (mut notes, tables) = notes.await.map_err(|error| Failure::with_details(FailureKind::Unknown, error.to_string()))?;
        if tables {
            for &name in REFS {
                let answer = self.command("rev-parse").options(&["--verify", "--quiet", name]).done_with(&[0, 1]).await?;
                if answer.code == Some(0) {
                    notes.insert(name, answer.stdout);
                }
            }
        }
        Ok(understand(&notes, head))
    }
}

fn read_notes(git_dir: &Path) -> Notes {
    let mut notes = Notes::new();
    for &name in FOLDERS {
        if git_dir.join(name).is_dir() {
            notes.insert(name, Vec::new());
        }
    }
    for &name in NOTES {
        let file = git_dir.join(name);
        // Another program can take a note away at any moment, so one that can't be read is one that is not there.
        if !file.is_file() {
            continue;
        }
        let mut content = Vec::new();
        if File::open(&file).and_then(|file| file.take(NOTE_MAX).read_to_end(&mut content)).is_ok() {
            notes.insert(name, content);
        }
    }
    notes
}

fn understand(notes: &Notes, head: &Head) -> Option<Operation> {
    let line = |name: &str| notes.get(name).and_then(|note| note.split(|&byte| byte == b'\n').next()).map(<[u8]>::trim_ascii);
    let id = |name: &str| line(name).and_then(bytes::id);
    let number = |name: &str| line(name).and_then(bytes::number::<u32>);
    // `refs/heads/x`, or `detached HEAD`.
    let branch = |name: &str| line(name).and_then(|name| RefName::new(name).ok()).and_then(|name| name.branch());
    let there = |name: &str| notes.contains_key(name);
    let now = |kind, other: Option<ObjectId>| Operation {
        kind,
        branch: head.branch().cloned(),
        other,
        before: head.commit().cloned(),
        step: None,
    };

    // A rebase picks commits, so it comes before what a pick leaves behind.
    if there("rebase-merge") {
        return Some(Operation {
            kind: OperationKind::Rebase,
            branch: branch("rebase-merge/head-name"),
            other: id("rebase-merge/onto"),
            before: id("rebase-merge/orig-head"),
            step: number("rebase-merge/msgnum").zip(number("rebase-merge/end")),
        });
    }
    if there("rebase-apply") {
        let mail = there("rebase-apply/applying");
        return Some(Operation {
            kind: if mail { OperationKind::ApplyMail } else { OperationKind::Rebase },
            branch: if mail { head.branch().cloned() } else { branch("rebase-apply/head-name") },
            other: id("rebase-apply/onto"),
            before: id("rebase-apply/orig-head"),
            step: number("rebase-apply/next").zip(number("rebase-apply/last")),
        });
    }
    if there("MERGE_HEAD") {
        return Some(now(OperationKind::Merge, id("MERGE_HEAD")));
    }
    // Between two of several picks there is no ref, only the list of what comes.
    let next = line("sequencer/todo").and_then(|line| line.split(|&byte| byte == b' ').next());
    let picks = [
        (OperationKind::CherryPick, "CHERRY_PICK_HEAD", [&b"pick"[..], b"p"]),
        (OperationKind::Revert, "REVERT_HEAD", [&b"revert"[..], b"revert"]),
    ];
    let pick = picks.iter().find(|(_, name, _)| there(name));
    if let Some((kind, name, _)) = pick.or_else(|| picks.iter().find(|(_, _, words)| next.is_some_and(|next| words.contains(&next)))) {
        let mut operation = now(*kind, id(name));
        operation.before = id("sequencer/head").or(operation.before);
        return Some(operation);
    }
    if there("SQUASH_MSG") {
        // `Squashed commit of the following:`, an empty line, `commit <id>`: the newest one first.
        let other =
            notes["SQUASH_MSG"].split(|&byte| byte == b'\n').find_map(|line| bytes::id(line.strip_prefix(b"commit ")?.trim_ascii()));
        return Some(now(OperationKind::Squash, other));
    }
    if there("BISECT_LOG") {
        let start = line("BISECT_START").unwrap_or_default();
        return Some(Operation {
            kind: OperationKind::Bisect,
            branch: if bytes::id(start).is_some() { None } else { BranchName::new(start).ok() },
            other: None,
            before: bytes::id(start),
            step: None,
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn id(digit: char) -> ObjectId {
        ObjectId::parse(&digit.to_string().repeat(40)).unwrap()
    }

    fn main() -> BranchName {
        BranchName::new("main").unwrap()
    }

    fn read(notes: &[(&'static str, &str)]) -> Option<Operation> {
        let notes = notes.iter().map(|(name, text)| (*name, text.as_bytes().to_vec())).collect();
        understand(&notes, &Head::Branch(main(), id('a')))
    }

    fn operation(kind: OperationKind) -> Operation {
        Operation { kind, branch: Some(main()), other: Some(id('b')), before: Some(id('a')), step: None }
    }

    #[test]
    fn nothing_is_going_on() {
        assert_eq!(read(&[]), None);
        assert_eq!(read(&[("BISECT_START", "main\n")]), None);
    }

    #[test]
    fn a_rebase_hides_the_pick_in_it() {
        let (onto, orig) = (format!("{}\n", id('b')), format!("{}\n", id('c')));
        let notes = [
            ("rebase-merge", ""),
            ("rebase-merge/head-name", "refs/heads/side\n"),
            ("rebase-merge/onto", &onto),
            ("rebase-merge/orig-head", &orig),
            ("rebase-merge/msgnum", "2\n"),
            ("rebase-merge/end", "5\n"),
            ("CHERRY_PICK_HEAD", &onto),
        ];
        let wanted = Operation {
            kind: OperationKind::Rebase,
            branch: Some(BranchName::new("side").unwrap()),
            other: Some(id('b')),
            before: Some(id('c')),
            step: Some((2, 5)),
        };
        assert_eq!(read(&notes), Some(wanted));
        let detached = read(&[("rebase-merge", ""), ("rebase-merge/head-name", "detached HEAD\n")]).unwrap();
        assert_eq!((detached.kind, detached.branch), (OperationKind::Rebase, None));
    }

    #[test]
    fn mails_and_the_older_rebase_share_a_folder() {
        let mail =
            read(&[("rebase-apply", ""), ("rebase-apply/applying", ""), ("rebase-apply/next", "1"), ("rebase-apply/last", "3")]).unwrap();
        assert_eq!((mail.kind, mail.branch, mail.step), (OperationKind::ApplyMail, Some(main()), Some((1, 3))));
        let rebase = read(&[("rebase-apply", ""), ("rebase-apply/head-name", "refs/heads/side")]).unwrap();
        assert_eq!((rebase.kind, rebase.branch), (OperationKind::Rebase, Some(BranchName::new("side").unwrap())));
    }

    #[test]
    fn what_comes_into_the_branch() {
        let other = format!("{}\n", id('b'));
        assert_eq!(read(&[("MERGE_HEAD", &other)]), Some(operation(OperationKind::Merge)));
        assert_eq!(read(&[("CHERRY_PICK_HEAD", &other)]), Some(operation(OperationKind::CherryPick)));
        assert_eq!(read(&[("REVERT_HEAD", &other)]), Some(operation(OperationKind::Revert)));
        let squash = format!("Squashed commit of the following:\n\ncommit {other}Author: Mara\n\ncommit {}\n", id('c'));
        assert_eq!(read(&[("SQUASH_MSG", &squash)]), Some(operation(OperationKind::Squash)));
    }

    #[test]
    fn several_picks_are_known_between_two_of_them() {
        let start = format!("{}\n", id('c'));
        let picking = read(&[("sequencer/todo", "pick 1234567 Fold\n"), ("sequencer/head", &start)]).unwrap();
        assert_eq!((picking.kind, picking.other, picking.before), (OperationKind::CherryPick, None, Some(id('c'))));
        assert_eq!(read(&[("sequencer/todo", "revert 1234567 Fold\n")]).unwrap().kind, OperationKind::Revert);
    }

    #[test]
    fn a_search_knows_where_it_began() {
        let from_branch = read(&[("BISECT_LOG", "x"), ("BISECT_START", "main\n")]).unwrap();
        assert_eq!((from_branch.kind, from_branch.branch, from_branch.before), (OperationKind::Bisect, Some(main()), None));
        let from_commit = read(&[("BISECT_LOG", "x"), ("BISECT_START", id('c').as_str())]).unwrap();
        assert_eq!((from_commit.branch, from_commit.before), (None, Some(id('c'))));
    }

    proptest! {
        #[test]
        fn nothing_breaks_it(name in proptest::sample::select([NOTES, FOLDERS].concat()), folder in proptest::sample::select(FOLDERS), bytes in proptest::collection::vec(any::<u8>(), 0..60)) {
            let head = Head::Detached(id('a'));
            let _ = understand(&Notes::from([(name, bytes.clone())]), &head);
            let _ = understand(&Notes::from([(folder, Vec::new()), (name, bytes)]), &head);
        }
    }
}
