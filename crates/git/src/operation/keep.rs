//! What can be taken back.
//!
//! Before an operation changes something, a commit of our own is made and `refs/asya-for-git/undo/<number>` set to it. Its parents are the commits that would
//! be lost, so that `gc` can't take them; its message says in lines for programs what was done and what stood where. The last twenty are kept, and beside
//! them those of an operation that still waits. What belongs together is one of the twenty: all conflicts that are solved one after the other, all files that
//! are taken out of the index one after the other.
//!
//! A record that was begun and whose operation is over, because the app was killed or somebody ended it in a terminal, is closed when the next one is made:
//! it keeps all it has, but nothing is moved back by it any more, since nobody knows what came after it.
//!
//! Nothing was released before the lines `head` and `files` came into a record, so older ones are not brought over, on purpose: their files are not named.
//!
//! Something is taken back only if it still stands as the operation left it. Whatever came after it is newer work, and nothing newer is ever given up
//! for something older.

use std::{path::PathBuf, time::SystemTime};

use asya_for_git_model::{BranchName, Failure, FailureKind, ObjectId, Operation, OperationKind, RefName, RepoPath, Revision, Status};

use super::{Control, Course, branch_of, busy, conflict::place_of, dirty, index::Entry, nothing_waits};
use crate::{
    Repository,
    bytes::{self, Malformed},
    read::ConfigKey,
    run::{Raw, Words},
};

const UNDO: &str = "refs/asya-for-git/undo/";
/// Tags have objects of their own, and a commit can't have one as its parent.
const KEPT: &str = "refs/asya-for-git/kept/";
/// So many are kept for each repository.
const MOST: usize = 20;
/// The first line of our commits.
const TITLE: &str = "asya-for-git: something that can be taken back";
/// Git reads a commit with thousands of parents slowly.
const PARENTS: usize = 200;

/// What an [`Undo`] takes back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Takes {
    /// A commit.
    Commit,
    /// A commit that took the place of the last one.
    Amend,
    /// The undoing of a commit, or of anything else: it is done again.
    Undo,
    /// A merge.
    Merge,
    /// A merge that became one commit.
    SquashMerge,
    /// What a pull brought.
    Pull,
    /// A rebase.
    Rebase,
    /// Commits that were joined, renamed or put in another order.
    Rewrite,
    /// Commits copied from elsewhere.
    CherryPick,
    /// Commits that take back others.
    Revert,
    /// A reset.
    Reset,
    /// What was staged of discarded files. The files themselves are in the trash.
    Discard,
    /// What was staged of files that were taken out of the index.
    Unstage,
    /// A stash that was dropped, replaced or brought back.
    DropStash,
    /// A branch that was deleted here or at a remote.
    DeleteBranch,
    /// A tag that was deleted.
    DeleteTag,
    /// A remote that was removed, with what was fetched from it.
    RemoveRemote,
    /// The commits a forced push replaced at the remote.
    ForcePush,
    /// What was checked out and staged in a worktree that was removed.
    RemoveWorktree,
    /// The solutions in a merge or the like that was given up.
    Abort,
    /// The solving of conflicts. Each time it is taken back, what was solved last is in conflict again, and what was solved before that stays.
    Solve,
}

const TAKES: &[(Takes, &str)] = &[
    (Takes::Commit, "commit"),
    (Takes::Amend, "amend"),
    (Takes::Undo, "undo"),
    (Takes::Merge, "merge"),
    (Takes::SquashMerge, "squash-merge"),
    (Takes::Pull, "pull"),
    (Takes::Rebase, "rebase"),
    (Takes::Rewrite, "rewrite"),
    (Takes::CherryPick, "cherry-pick"),
    (Takes::Revert, "revert"),
    (Takes::Reset, "reset"),
    (Takes::Discard, "discard"),
    (Takes::Unstage, "unstage"),
    (Takes::DropStash, "drop-stash"),
    (Takes::DeleteBranch, "delete-branch"),
    (Takes::DeleteTag, "delete-tag"),
    (Takes::RemoveRemote, "remove-remote"),
    (Takes::ForcePush, "force-push"),
    (Takes::RemoveWorktree, "remove-worktree"),
    (Takes::Abort, "abort"),
    (Takes::Solve, "solve"),
];

/// What a file belongs to that is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeptFrom {
    /// What was staged, before the index changed.
    Staged,
    /// The file as it stood on the disk before its conflict was solved.
    Solving,
    /// The file as it stood before a merge or the like was given up, or a commit of it was left out.
    GivingUp,
    /// The file as it stood in conflict before it was discarded.
    Discarding,
    /// A stash that was dropped, replaced or brought back.
    Stashed,
    /// Changes that a reset put away.
    PutAway,
    /// What was staged in a worktree that was removed.
    Worktree,
}

const FROM: &[(KeptFrom, &str)] = &[
    (KeptFrom::Staged, "staged"),
    (KeptFrom::Solving, "solving"),
    (KeptFrom::GivingUp, "giving-up"),
    (KeptFrom::Discarding, "discarding"),
    (KeptFrom::Stashed, "stashed"),
    (KeptFrom::PutAway, "put-away"),
    (KeptFrom::Worktree, "worktree"),
];

/// Whether it can be taken back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UndoState {
    /// Yes, as long as nothing newer came after it. Solved conflicts only while the same merge or the like still waits at the same step.
    Ready,
    /// The operation still waits for the user, or it was cut off.
    Unfinished,
    /// Not by one step: the contents are kept and can be looked at with [`Repository::kept`].
    OnlyKept,
}

/// Something that can be taken back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Undo {
    /// Its number. Later ones have higher ones.
    pub number: u64,
    /// What it takes back.
    pub takes: Takes,
    /// Whether it can be.
    pub state: UndoState,
    /// When it was done.
    pub made: SystemTime,
    /// The branch or tag it is about, if it is only one.
    pub reference: Option<RefName>,
    /// Where that or `HEAD` stood before.
    pub before: Option<ObjectId>,
    /// And after it.
    pub after: Option<ObjectId>,
    /// Commits and trees that hold contents nothing else may hold. [`Repository::kept`] says what is in them.
    pub kept: Vec<ObjectId>,
}

/// A ref, or `HEAD` without a branch, that stood somewhere else before.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Move {
    pub(super) name: Option<RefName>,
    pub(super) before: Option<ObjectId>,
    pub(super) after: Option<ObjectId>,
}

/// Files as they were.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Stand {
    pub(super) of: KeptFrom,
    /// A tree, a commit of ours that holds one, or a stash.
    pub(super) id: ObjectId,
    /// Commits that have most of it as well: only what none of them has is told. With none of them all of it is.
    pub(super) beside: Vec<ObjectId>,
}

/// Conflicts that were solved in one go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Solve {
    /// What waited then, and at which step ([`place_of`]). One word.
    pub(super) at: String,
    /// A commit with the stages of the conflicts: `1/name`, `2/name` and `3/name`. Nothing else may have what git made for a conflict.
    pub(super) stages: ObjectId,
    /// A commit with the files as they stood on the disk. It is among the [`Record::files`].
    pub(super) held: ObjectId,
    /// What they were solved with.
    pub(super) files: Vec<(RepoPath, Entry)>,
}

/// What stands in the message of our commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Record {
    pub(super) takes: Takes,
    pub(super) finished: bool,
    /// Whether the files go along with the commit, or stay as they are.
    pub(super) follow: bool,
    /// Where it was done, by the folder of git for that worktree.
    pub(super) worktree: PathBuf,
    pub(super) moves: Vec<Move>,
    /// The trees of the user's index before and after.
    pub(super) index: Option<(ObjectId, Option<ObjectId>)>,
    /// The commit that was checked out, where nothing moves: what was staged is told beside it.
    pub(super) head: Option<ObjectId>,
    /// Changes that were put away on the way and come back with it.
    pub(super) away: Option<ObjectId>,
    /// A stash and its message.
    pub(super) stash: Option<(ObjectId, Vec<u8>)>,
    pub(super) settings: Vec<(String, Vec<u8>)>,
    /// The message for a commit that is only made when the user goes on.
    pub(super) message: Option<String>,
    /// What came in with a merge or was the new ground of a rebase: by this an operation that waits is known again.
    pub(super) other: Option<ObjectId>,
    /// Commits that are only kept.
    pub(super) kept: Vec<ObjectId>,
    /// Files that are only kept, the newest last.
    pub(super) files: Vec<Stand>,
    /// In the order they were solved.
    pub(super) solves: Vec<Solve>,
}

/// A record that has its ref.
#[derive(Debug, Clone)]
pub(super) struct Kept {
    pub(super) number: u64,
    pub(super) record: Record,
    made: SystemTime,
    id: ObjectId,
}

impl Record {
    pub(super) fn new(course: &Course<'_>, takes: Takes) -> Self {
        Self {
            takes,
            finished: false,
            follow: false,
            worktree: course.repository.layout().git_dir.clone(),
            moves: Vec::new(),
            index: None,
            head: None,
            away: None,
            stash: None,
            settings: Vec::new(),
            message: None,
            other: None,
            kept: Vec::new(),
            files: Vec::new(),
            solves: Vec::new(),
        }
    }

    /// `HEAD` moves, with its branch if it has one.
    pub(super) fn moving(mut self, name: Option<RefName>, before: Option<ObjectId>, after: Option<ObjectId>) -> Self {
        self.moves.push(Move { name, before, after });
        self
    }

    fn state(&self) -> UndoState {
        let nothing = self.moves.is_empty() && self.stash.is_none() && self.index.is_none() && self.settings.is_empty();
        if nothing && self.solves.is_empty() {
            UndoState::OnlyKept
        } else if self.finished {
            UndoState::Ready
        } else {
            UndoState::Unfinished
        }
    }

    fn write(&self) -> String {
        let hex = |bytes: &[u8]| if bytes.is_empty() { "-".to_owned() } else { bytes::hex(bytes) };
        let id = |id: &Option<ObjectId>| id.as_ref().map_or_else(|| "-".to_owned(), ToString::to_string);
        let takes = TAKES.iter().find(|(takes, _)| *takes == self.takes).map_or("", |(_, word)| word);
        let mut lines = vec![TITLE.to_owned(), String::new(), format!("takes {takes}")];
        if self.finished {
            lines.push("finished".to_owned());
        }
        if self.follow {
            lines.push("follow".to_owned());
        }
        lines.push(format!("worktree {}", hex(bytes::of(self.worktree.as_os_str()))));
        for Move { name, before, after } in &self.moves {
            let name = name.as_ref().map_or_else(|| "HEAD".to_owned(), |name| hex(name.as_bytes()));
            lines.push(format!("move {name} {} {}", id(before), id(after)));
        }
        if let Some((before, after)) = &self.index {
            lines.push(format!("index {before} {}", id(after)));
        }
        lines.extend(self.head.iter().map(|head| format!("head {head}")));
        lines.extend(self.away.iter().map(|away| format!("away {away}")));
        lines.extend(self.stash.iter().map(|(stash, message)| format!("stash {stash} {}", hex(message))));
        lines.extend(self.settings.iter().map(|(key, value)| format!("setting {} {}", hex(key.as_bytes()), hex(value))));
        lines.extend(self.message.iter().map(|message| format!("message {}", hex(message.as_bytes()))));
        lines.extend(self.other.iter().map(|other| format!("other {other}")));
        lines.extend(self.kept.iter().map(|kept| format!("kept {kept}")));
        for Stand { of, id, beside } in &self.files {
            let of = FROM.iter().find(|(from, _)| from == of).map_or("", |(_, word)| word);
            lines.push(beside.iter().fold(format!("files {of} {id}"), |line, id| format!("{line} {id}")));
        }
        for Solve { at, stages, held, files } in &self.solves {
            lines.push(format!("solve {at} {stages} {held}"));
            lines.extend(files.iter().map(|(file, entry)| {
                let entry = entry.as_ref().map_or_else(|| "- -".to_owned(), |(mode, id)| format!("{mode:06o} {id}"));
                format!("solved {entry} {}", hex(file.as_bytes()))
            }));
        }
        lines.push(String::new());
        lines.join("\n")
    }

    fn read(text: &str) -> Option<Self> {
        let mut lines = text.strip_prefix(TITLE)?.lines().filter(|line| !line.is_empty());
        let takes = lines.next()?.strip_prefix("takes ")?;
        let takes = TAKES.iter().find(|(_, word)| *word == takes)?.0;
        let mut record = Self {
            takes,
            finished: false,
            follow: false,
            worktree: PathBuf::new(),
            moves: Vec::new(),
            index: None,
            head: None,
            away: None,
            stash: None,
            settings: Vec::new(),
            message: None,
            other: None,
            kept: Vec::new(),
            files: Vec::new(),
            solves: Vec::new(),
        };
        let id = |word: &str| bytes::id(word.as_bytes());
        let maybe = |word: &str| if word == "-" { Some(None) } else { id(word).map(Some) };
        for line in lines {
            let words: Vec<_> = line.split(' ').collect();
            match words[..] {
                ["finished"] => record.finished = true,
                ["follow"] => record.follow = true,
                ["worktree", folder] => record.worktree = bytes::path(&unhex(folder)?)?,
                ["move", name, before, after] => {
                    let name = if name == "HEAD" { None } else { Some(RefName::new(unhex(name)?).ok()?) };
                    record.moves.push(Move { name, before: maybe(before)?, after: maybe(after)? });
                }
                ["index", before, after] => record.index = Some((id(before)?, maybe(after)?)),
                ["head", head] => record.head = Some(id(head)?),
                ["away", away] => record.away = Some(id(away)?),
                ["stash", stash, message] => record.stash = Some((id(stash)?, unhex(message)?)),
                ["setting", key, value] => record.settings.push((String::from_utf8(unhex(key)?).ok()?, unhex(value)?)),
                ["message", message] => record.message = Some(String::from_utf8(unhex(message)?).ok()?),
                ["other", other] => record.other = Some(id(other)?),
                ["kept", kept] => record.kept.push(id(kept)?),
                ["files", of, files, ref beside @ ..] => {
                    let of = FROM.iter().find(|(_, word)| *word == of)?.0;
                    record.files.push(Stand { of, id: id(files)?, beside: beside.iter().map(|word| id(word)).collect::<Option<_>>()? });
                }
                ["solve", at, stages, held] => {
                    record.solves.push(Solve { at: at.to_owned(), stages: id(stages)?, held: id(held)?, files: Vec::new() });
                }
                ["solved", mode, object, file] => {
                    let entry = if mode == "-" { None } else { Some((bytes::mode(mode.as_bytes())?, id(object)?)) };
                    record.solves.last_mut()?.files.push((RepoPath::new(unhex(file)?).ok()?, entry));
                }
                _ => return None,
            }
        }
        Some(record)
    }

    /// Whether it was made for what waits now. One can be left from an operation that somebody ended in a terminal, and the next one can begin at the same
    /// commit.
    pub(super) fn is_of(&self, operation: &Operation) -> bool {
        let kinds: &[Takes] = match operation.kind {
            OperationKind::Merge => &[Takes::Merge, Takes::Pull],
            OperationKind::Squash => &[Takes::SquashMerge],
            OperationKind::Rebase => &[Takes::Rebase, Takes::Pull, Takes::Rewrite],
            OperationKind::CherryPick => &[Takes::CherryPick],
            OperationKind::Revert => &[Takes::Revert],
            OperationKind::Bisect | OperationKind::ApplyMail => &[],
        };
        let Some(moved) = self.moves.first() else { return false };
        // Among several commits that are copied, another one comes in each time.
        let has_other = matches!(operation.kind, OperationKind::Merge | OperationKind::Rebase);
        let other = !has_other || self.other.is_none() || operation.other.is_none() || self.other == operation.other;
        let branch = operation.branch.as_ref().is_none_or(|branch| moved.name.as_ref() == Some(&branch.to_ref()));
        kinds.contains(&self.takes) && moved.before == operation.before && other && branch
    }

    /// All that it has is only kept from now on.
    fn close(&mut self) {
        // The files as they were are kept anyway. The stages are of no use without the operation.
        self.solves.clear();
        let mut files = self.stands();
        // The newest stands last.
        files.reverse();
        let moved = std::mem::take(&mut self.moves).into_iter().filter_map(|moved| moved.before);
        self.kept = moved.chain(std::mem::take(&mut self.kept)).collect();
        self.files = files;
        (self.index, self.head, self.away, self.stash, self.message) = (None, None, None, None, None);
        self.settings.clear();
        self.finished = true;
    }

    /// All files as they were, the newest first.
    pub(super) fn stands(&self) -> Vec<Stand> {
        let before = self.head.as_ref().or_else(|| self.moves.first()?.before.as_ref());
        let of = |of, id: &ObjectId, beside| Stand { of, id: id.clone(), beside };
        let index = self.index.iter().map(|(index, _)| of(KeptFrom::Staged, index, before.cloned().into_iter().collect()));
        let stash = self.stash.iter().map(|(stash, _)| of(KeptFrom::Stashed, stash, Vec::new()));
        let away = self.away.iter().map(|away| of(KeptFrom::PutAway, away, Vec::new()));
        index.chain(stash).chain(away).chain(self.files.iter().rev().cloned()).collect()
    }

    /// The commits that something moved away from, or that are only kept. A tag can be among them.
    pub(super) fn commits(&self) -> impl Iterator<Item = &ObjectId> {
        self.moves.iter().filter_map(|moved| moved.before.as_ref()).chain(&self.kept)
    }

    /// All that must not get lost: commits, trees and tags.
    fn holds(&self) -> Vec<&ObjectId> {
        let files = self.files.iter().map(|stand| &stand.id);
        let index = self.index.iter().map(|(before, _)| before);
        let stash = self.stash.iter().map(|(stash, _)| stash);
        let stages = self.solves.iter().map(|solve| &solve.stages);
        self.commits().chain(index).chain(&self.away).chain(stash).chain(files).chain(stages).collect()
    }
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if text == "-" {
        return Some(Vec::new());
    }
    let digits: Vec<_> = text.chars().map(|c| c.to_digit(16)).collect::<Option<_>>()?;
    digits.chunks(2).map(|pair| u8::try_from(pair.first()? * 16 + pair.get(1)?).ok()).collect()
}

fn undo_ref(number: u64) -> Result<RefName, Failure> {
    Ok(RefName::new(format!("{UNDO}{number}")).map_err(|_| Malformed("a number"))?)
}

impl Repository {
    /// What can be taken back, the newest first.
    ///
    /// # Errors
    /// If git fails.
    pub async fn undos(&self) -> Result<Vec<Undo>, Failure> {
        let records = self.records().await?;
        let layout = self.layout();
        // A solved conflict comes back only where it was solved, also if what waited there was ended in a terminal since.
        let is_asked = !layout.bare && records.iter().any(|kept| !kept.record.solves.is_empty());
        let place = if is_asked { Some(place_of(&self.status(0).await?.status)) } else { None };
        let is_over = |record: &Record| {
            record.solves.last().is_some_and(|last| record.worktree != layout.git_dir || place.as_ref() != Some(&last.at))
        };
        let shown = |kept: Kept| {
            let is_over = is_over(&kept.record);
            let undo = shown(kept);
            if is_over { Undo { state: UndoState::OnlyKept, ..undo } } else { undo }
        };
        Ok(records.into_iter().map(shown).collect())
    }

    /// The records, the newest first. One that can't be read was made by a later version of this app and is left alone.
    pub(super) async fn records(&self) -> Result<Vec<Kept>, Failure> {
        let format = "--format=%(refname)%00%(objectname)%00%(committerdate:raw)%00%(contents)%00";
        let answer = self.command("for-each-ref").option(format).value(&Words(UNDO)).done().await?;
        let mut records: Vec<_> = bytes::records(&answer.stdout, 4)?.into_iter().filter_map(|record| parse(&record)).collect();
        records.sort_by_key(|kept| std::cmp::Reverse(kept.number));
        Ok(records)
    }

    /// Takes something back. That can mostly be taken back again: it is an [`Undo`] itself then, and its number is the answer. A branch, a tag, a remote or a
    /// stash that came back is simply deleted again, and a conflict is solved again.
    ///
    /// Of solved conflicts ([`Takes::Solve`]) the last ones come back, those of one call, with the file as it was before. The number stays good for those before them.
    ///
    /// # Errors
    /// `ChangedMeanwhile` if something newer came after it or what had the conflict does not wait at that step any more, `WouldOverwrite` if files have
    /// changes that would be lost, `Conflicts` while a merge or
    /// the like waits, `BranchElsewhere` if another worktree has the branch out, `Exists` if a setting is there again. Nothing was changed then.
    pub async fn take_back(&self, number: u64, control: &Control) -> Result<Option<u64>, Failure> {
        let course = Course::begin(self, control).await?;
        let kept = self.records().await?.into_iter().find(|kept| kept.number == number);
        let kept = kept.ok_or_else(|| Failure::new(FailureKind::ChangedMeanwhile))?;
        course.take_back(&kept).await
    }

    /// Forgets that something could be taken back.
    ///
    /// # Errors
    /// If git fails.
    pub async fn forget(&self, number: u64) -> Result<(), Failure> {
        let control = Control::default();
        let course = Course::begin(self, &control).await?;
        match self.records().await?.iter().find(|kept| kept.number == number) {
            Some(kept) => course.forget(kept).await,
            None => Ok(()),
        }
    }
}

impl Repository {
    /// What kind each of these objects is. Those that are not there are left out: a ref can stand at nothing in a damaged repository.
    pub(super) async fn kinds(&self, ids: &[&ObjectId]) -> Result<Vec<(ObjectId, String)>, Failure> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let question = ids.iter().flat_map(|id| format!("{id}\n").into_bytes()).collect();
        let answer = self.command("cat-file").option("--batch-check").input(question).done().await?;
        let lines = answer.stdout.split(|&byte| byte == b'\n');
        let kinds = lines.filter_map(|line| {
            let mut words = line.split(|&byte| byte == b' ');
            let (id, kind) = (bytes::id(words.next()?)?, bytes::text(words.next()?));
            words.next().map(|_| (id, kind))
        });
        Ok(kinds.collect())
    }
}

fn parse(record: &[&[u8]]) -> Option<Kept> {
    let [name, id, made, text] = record[..] else { return None };
    let number = bytes::number(name.strip_prefix(UNDO.as_bytes())?)?;
    Some(Kept { number, id: bytes::id(id)?, made: bytes::moment(made).0, record: Record::read(std::str::from_utf8(text).ok()?)? })
}

fn shown(kept: Kept) -> Undo {
    let Kept { number, record, made, .. } = kept;
    let state = record.state();
    let only = if let [only] = &record.moves[..] { Some(only.clone()) } else { None };
    let (reference, before, after) = only.map_or((None, None, None), |only| (only.name, only.before, only.after));
    let files = record.files.into_iter().map(|stand| stand.id);
    let kept = record.kept.into_iter().chain(files).chain(record.stash.map(|(stash, _)| stash)).chain(record.away).collect();
    Undo { number, takes: record.takes, state, made, reference, before, after, kept }
}

impl Course<'_> {
    /// Keeps what an operation is about to change.
    pub(super) async fn keep(&self, record: Record) -> Result<Kept, Failure> {
        let records = self.close_stale(self.repository.records().await?).await?;
        let id = self.write_record(&record).await?;
        let mut number = records.first().map_or(1, |newest| newest.number + 1);
        // Another program, a second app for one, may take the same number.
        loop {
            let name = undo_ref(number)?;
            let order = [&b"create "[..], name.as_bytes(), b"\0", id.as_str().as_bytes(), b"\0"].concat();
            match self.tidy("update-ref").options(&["--stdin", "-z"]).input(order).done().await {
                Ok(_) => break,
                Err(_) if self.at(Some(&name)).await?.is_some() => number += 1,
                Err(failure) => return Err(failure),
            }
        }
        let kept = Kept { number, record, made: SystemTime::now(), id };
        self.keep_tags(&kept).await?;
        for old in records.iter().filter(|old| old.record.state() != UndoState::Unfinished).skip(MOST - 1) {
            self.forget(old).await?;
        }
        Ok(kept)
    }

    /// Closes the records of this worktree, and of those that are gone, that were begun and whose operation does not wait any more; also those of conflicts that
    /// were solved in it.
    async fn close_stale(&self, mut records: Vec<Kept>) -> Result<Vec<Kept>, Failure> {
        let here = &self.repository.layout().git_dir;
        let is_open = |kept: &Kept| {
            let waits = kept.record.state() == UndoState::Unfinished || !kept.record.solves.is_empty();
            waits && (kept.record.worktree == *here || !kept.record.worktree.is_dir())
        };
        if !records.iter().any(is_open) {
            return Ok(records);
        }
        // A bare repository has no files, and so nothing waits in it.
        let status = if self.repository.layout().bare { None } else { Some(self.status().await?) };
        let still = |record: &Record| {
            status.as_ref().is_some_and(|status| match record.solves.last() {
                Some(solve) => record.worktree == *here && solve.at == place_of(status),
                None => status.operation.as_ref().is_some_and(|operation| record.is_of(operation)),
            })
        };
        for kept in records.iter_mut().filter(|kept| is_open(kept)) {
            if !still(&kept.record) {
                self.close(kept).await?;
            }
        }
        Ok(records)
    }

    /// What was begun can't be taken back, but something may be gone all the same: all of it stays kept.
    pub(super) async fn close(&self, kept: &mut Kept) -> Result<(), Failure> {
        kept.record.close();
        self.rewrite_record(kept).await
    }

    /// The newest record, if it is of this kind and of this worktree and nothing else came after it: what is done now belongs to it.
    pub(super) async fn newest(&self, takes: Takes) -> Result<Option<Kept>, Failure> {
        let newest = self.repository.records().await?.into_iter().next();
        Ok(newest
            .filter(|kept| kept.record.takes == takes && kept.record.finished && kept.record.worktree == self.repository.layout().git_dir))
    }

    /// The operation is done: from now on it can be taken back. Where the refs stand now is read, not guessed.
    pub(super) async fn finish(&self, kept: Kept) -> Result<u64, Failure> {
        self.finish_at(kept, None).await
    }

    /// The same where the operation left its branch at `made`, and something else can have come on top since.
    pub(super) async fn finish_at(&self, mut kept: Kept, made: Option<&ObjectId>) -> Result<u64, Failure> {
        for moved in &mut kept.record.moves {
            moved.after = match made {
                Some(made) => Some(made.clone()),
                None => self.at(moved.name.as_ref()).await?,
            };
        }
        if let Some((_, after)) = &mut kept.record.index {
            *after = Some(self.staged_tree().await?);
        }
        kept.record.finished = true;
        kept.record.message = None;
        self.rewrite_record(&mut kept).await?;
        Ok(kept.number)
    }

    /// Writes a record again after something in it changed.
    pub(super) async fn rewrite_record(&self, kept: &mut Kept) -> Result<(), Failure> {
        let id = self.write_record(&kept.record).await?;
        let name = undo_ref(kept.number)?;
        let order = [&b"update "[..], name.as_bytes(), b"\0", id.as_str().as_bytes(), b"\0", kept.id.as_str().as_bytes(), b"\0"].concat();
        self.tidy("update-ref").options(&["--stdin", "-z"]).input(order).done().await?;
        kept.id = id;
        Ok(())
    }

    /// Nothing was changed after all, or it is too old.
    pub(super) async fn forget(&self, kept: &Kept) -> Result<(), Failure> {
        let mut order = Vec::new();
        for name in std::iter::once(undo_ref(kept.number)?).chain(self.kept_tags(kept.number).await?) {
            order.extend([&b"delete "[..], name.as_bytes(), b"\0\0"].concat());
        }
        self.tidy("update-ref").options(&["--stdin", "-z"]).input(order).done().await?;
        Ok(())
    }

    /// The record of the operation that waits in this worktree.
    pub(super) async fn unfinished(&self, operation: &Operation) -> Result<Option<Kept>, Failure> {
        let here = &self.repository.layout().git_dir;
        let is_it =
            |kept: &Kept| kept.record.state() == UndoState::Unfinished && kept.record.worktree == *here && kept.record.is_of(operation);
        Ok(self.repository.records().await?.into_iter().find(is_it))
    }

    async fn write_record(&self, record: &Record) -> Result<ObjectId, Failure> {
        let mut parents = Vec::new();
        for (id, kind) in self.kinds(&record.holds()).await? {
            match kind.as_str() {
                "commit" => parents.push(id),
                "tree" => parents.push(self.held(&id).await?),
                // A tag gets a ref of its own; a file never stands here.
                _ => {}
            }
        }
        parents.sort();
        parents.dedup();
        let empty = self.repository.layout().objects.empty_tree();
        // Git knows it without having it, but `git fsck` names it as missing.
        self.tidy("mktree").input(Vec::new()).done().await?;
        while parents.len() > PARENTS {
            let mut joined = Vec::new();
            for some in parents.chunks(PARENTS) {
                joined.push(self.own_commit(&empty, some, "asya-for-git: commits that are kept\n").await?);
            }
            parents = joined;
        }
        self.own_commit(&empty, &parents, &record.write()).await
    }

    /// A commit that holds a tree.
    pub(super) async fn held(&self, tree: &ObjectId) -> Result<ObjectId, Failure> {
        self.own_commit(&Revision::Object(tree.clone()), &[], "asya-for-git: files that are kept\n").await
    }

    /// A commit of ours. `commit-tree` starts no hook and signs nothing.
    async fn own_commit(&self, tree: &Revision, parents: &[ObjectId], message: &str) -> Result<ObjectId, Failure> {
        let command =
            parents.iter().fold(self.tidy("commit-tree").value(tree), |command, parent| command.value(&Words("-p")).value(parent));
        let command = command.value(&Words("-F")).value(&Words("-")).input(message.into());
        // It needs no name of the user.
        let people =
            ["GIT_AUTHOR_NAME", "GIT_COMMITTER_NAME"].into_iter().fold(command, |command, name| command.variable(name, "Asya for Git"));
        let addresses = ["GIT_AUTHOR_EMAIL", "GIT_COMMITTER_EMAIL"];
        let command = addresses.into_iter().fold(people, |command, name| command.variable(name, "asya-for-git@localhost"));
        let answer = command.done().await?;
        Ok(bytes::id(bytes::one_answer(&answer.stdout)).ok_or(Malformed("the id of a commit"))?)
    }

    /// [`Repository::kinds`]
    pub(super) async fn kinds(&self, ids: &[&ObjectId]) -> Result<Vec<(ObjectId, String)>, Failure> {
        self.repository.kinds(ids).await
    }

    async fn keep_tags(&self, kept: &Kept) -> Result<(), Failure> {
        let mut order = Vec::new();
        for (place, (id, _)) in self.kinds(&kept.record.holds()).await?.into_iter().filter(|(_, kind)| kind == "tag").enumerate() {
            order.extend(format!("create {KEPT}{}/{place}\0{id}\0", kept.number).into_bytes());
        }
        if !order.is_empty() {
            self.tidy("update-ref").options(&["--stdin", "-z"]).input(order).done().await?;
        }
        Ok(())
    }

    async fn kept_tags(&self, number: u64) -> Result<Vec<RefName>, Failure> {
        let below = format!("{KEPT}{number}/");
        let answer = self.repository.command("for-each-ref").option("--format=%(refname)").value(&Words(&below)).done().await?;
        Ok(answer.stdout.split(|&byte| byte == b'\n').filter_map(|name| RefName::new(name).ok()).collect())
    }

    async fn take_back(&self, kept: &Kept) -> Result<Option<u64>, Failure> {
        let changed = || Failure::new(FailureKind::ChangedMeanwhile);
        let record = &kept.record;
        if record.state() != UndoState::Ready {
            return Err(changed());
        }
        if !record.solves.is_empty() {
            self.back_to_conflict(kept.clone()).await?;
            return Ok(None);
        }
        let here = record.worktree == self.repository.layout().git_dir;
        let bare = self.repository.layout().bare;
        let status = if bare { None } else { Some(self.status().await?) };
        let place = Place { files: status.is_some(), here, on: status.as_ref().and_then(|status| branch_of(&status.head)) };
        let head = record.moves.iter().find(|moved| place.is_head(moved));
        if let Some(Move { before: Some(before), after, .. }) = head.filter(|_| record.follow) {
            self.bring_files(after.as_ref(), before).await?;
        }
        self.stands_as_left(record, status.as_ref(), &place).await?;
        self.go_on()?;

        // It can be done again after that, and whatever only the state of now holds is still there if this is cut off.
        let mut again = Record::new(self, Takes::Undo);
        again.follow = record.follow;
        again.moves =
            record.moves.iter().map(|moved| Move { name: moved.name.clone(), before: moved.after.clone(), after: None }).collect();
        again.index = record.index.as_ref().and_then(|(_, after)| Some((after.clone()?, None)));
        let again = self.keep(again).await?;
        let moved = async {
            let order = order(record.moves.iter().filter(|moved| !place.is_head(moved)));
            if !order.is_empty() {
                self.tidy("update-ref").options(&["--stdin", "-z"]).input(order).done().await?;
            }
            match head {
                Some(head) => self.head_to(head.after.as_ref(), head.before.as_ref(), record.follow).await,
                None => Ok(()),
            }
        };
        if let Err(failure) = moved.await {
            self.forget(&again).await?;
            return Err(failure);
        }
        // From here on nothing that fails may leave the record behind as if it had not been used, or take it away before all came back.
        if let Some((before, _)) = &record.index {
            self.unlocked(|| self.tidy("read-tree").options(&["--reset", "-i"]).value(&Revision::Object(before.clone()))).await?;
            self.refresh().await;
        }
        for (key, value) in &record.settings {
            let command = self.repository.command("config").writes().options(&["--local", "--add"]).value(&Words(key));
            command.value(&Raw(value)).done().await?;
        }
        if let Some((stash, message)) = &record.stash {
            self.tidy("stash").option("store").value(&Words("--message")).value(&Raw(message)).value(stash).done().await?;
        }
        if let Some(away) = &record.away {
            self.give_back(away).await?;
        }
        self.forget(kept).await?;
        if record.index.is_none() && record.moves.iter().all(|moved| moved.after.is_none()) && head.is_none() {
            self.forget(&again).await?;
            return Ok(None);
        }
        self.finish(again).await.map(Some)
    }

    /// Whether everything is as the operation left it, and nothing stands where something comes back.
    async fn stands_as_left(&self, record: &Record, status: Option<&Status>, place: &Place) -> Result<(), Failure> {
        let changed = || Failure::new(FailureKind::ChangedMeanwhile);
        let is_head = |moved: &Move| place.is_head(moved);
        // Everything has to stand as it was left.
        for moved in &record.moves {
            if self.at(moved.name.as_ref()).await? != moved.after || (moved.name.is_none() && !is_head(moved)) {
                return Err(changed());
            }
        }
        if let Some((_, after)) = &record.index
            && (!place.here || record.moves.iter().any(|moved| !is_head(moved)) || Some(self.staged_tree().await?) != *after)
        {
            return Err(changed());
        }
        for (key, _) in &record.settings {
            if let Ok(name) = ConfigKey::new(key.as_str())
                && self.repository.setting(&name).await?.is_some_and(|found| found.scope == crate::Scope::Local)
            {
                return Err(Failure::new(FailureKind::Exists(key.clone())));
            }
        }
        let head = record.moves.iter().find(|moved| is_head(moved));
        if head.is_none() && record.away.is_some() {
            // Changes that were put away belong to that branch.
            return Err(changed());
        }
        // In a rebase no branch is checked out, but one is waited for.
        if let Some(status) = status.filter(|_| !record.moves.is_empty() || record.index.is_some()) {
            nothing_waits(status)?;
        }
        if let (Some(head), Some(status), true) = (head, status, record.follow) {
            let files = dirty(status);
            if !files.is_empty() {
                return Err(Failure::new(FailureKind::WouldOverwrite(files)));
            }
            let before = head.before.as_ref().ok_or_else(changed)?;
            self.nothing_in_the_way(head.after.as_ref(), before).await?;
            if let Some(away) = &record.away {
                let files = self.in_the_way_of_stash(away).await?;
                if !files.is_empty() {
                    return Err(Failure::new(FailureKind::WouldOverwrite(files)));
                }
            }
        }
        for moved in record.moves.iter().filter(|moved| !is_head(moved)) {
            if let Some(name) = &moved.name
                && let Some(folder) = self.repository.branches_named(name).await?.into_iter().find(|found| found.reference == *name)
                && let Some(folder) = folder.elsewhere
            {
                return Err(Failure::new(FailureKind::BranchElsewhere(folder)));
            }
        }
        Ok(())
    }

    /// Moves what is checked out, only from where it is thought to be. The files go along, or they stay and what differs is staged.
    pub(super) async fn head_to(&self, from: Option<&ObjectId>, to: Option<&ObjectId>, follow: bool) -> Result<(), Failure> {
        match (from, to) {
            (_, Some(to)) if from.is_some() => {
                if self.at(None).await?.as_ref() != from {
                    return Err(Failure::new(FailureKind::ChangedMeanwhile));
                }
                // `--keep` refuses if a file that has to change has changes of the user.
                let busy = if follow { busy(&self.status().await?) } else { Vec::new() };
                // Only the one that writes files takes long enough to be stopped.
                let command =
                    || if follow { self.command("reset").option("--keep") } else { self.changing("reset").option("--soft") }.value(to);
                if let Err(failure) = self.unlocked(command).await {
                    if self.at(None).await?.as_ref() == Some(to) {
                        // The word to stop came too late.
                        return Ok(());
                    }
                    if follow {
                        self.put_back(from, to, &busy).await?;
                    }
                    return Err(failure);
                }
            }
            (_, to) => {
                // Before the first commit there is only a name, and git moves it as it moves any other.
                let command = self.tidy("update-ref");
                match (from, to) {
                    (Some(from), None) => command.option("-d").value(&Words("HEAD")).value(from).done().await?,
                    (None, Some(to)) => {
                        let nothing = "0".repeat(self.repository.layout().objects.digits());
                        command.value(&Words("HEAD")).value(to).value(&Words(&nothing)).done().await?
                    }
                    _ => return Ok(()),
                };
            }
        }
        Ok(())
    }
}

/// Where something is taken back.
struct Place {
    /// It has files.
    files: bool,
    /// The operation was done in this worktree.
    here: bool,
    on: Option<RefName>,
}

impl Place {
    /// Whether this is what is checked out here.
    fn is_head(&self, moved: &Move) -> bool {
        self.files && moved.name == self.on && (moved.name.is_some() || self.here)
    }
}

/// The way back of these refs, for `update-ref --stdin -z`. Each has to stand where the operation left it.
fn order<'a>(moves: impl Iterator<Item = &'a Move>) -> Vec<u8> {
    let bytes = |id: &Option<ObjectId>| id.as_ref().map_or_else(Vec::new, |id| id.as_str().as_bytes().to_vec());
    let mut order = Vec::new();
    for moved in moves {
        let name = moved.name.as_ref().map_or(&b"HEAD"[..], RefName::as_bytes);
        let (before, after) = (bytes(&moved.before), bytes(&moved.after));
        order.extend(match (&moved.before, &moved.after) {
            (Some(_), None) => [&b"create "[..], name, b"\0", &before, b"\0"].concat(),
            (None, Some(_)) => [&b"delete "[..], name, b"\0", &after, b"\0"].concat(),
            _ => [&b"update "[..], name, b"\0", &before, b"\0", &after, b"\0"].concat(),
        });
    }
    order
}

impl Undo {
    /// The branch it is about.
    #[must_use]
    pub fn branch(&self) -> Option<BranchName> {
        self.reference.as_ref()?.branch()
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn record() -> Record {
        let id = |digit: &str| ObjectId::parse(&digit.repeat(40)).unwrap();
        Record {
            takes: Takes::Rebase,
            finished: true,
            follow: true,
            worktree: "/a b/.git".into(),
            moves: vec![
                Move { name: Some(RefName::new(&b"refs/heads/\xff"[..]).unwrap()), before: Some(id("1")), after: None },
                Move { name: None, before: None, after: Some(id("2")) },
            ],
            index: Some((id("3"), None)),
            head: None,
            away: Some(id("4")),
            stash: Some((id("5"), b"On main: x\ny".to_vec())),
            settings: vec![("remote.a b.url".into(), Vec::new())],
            message: Some("One\n\n# two\n".into()),
            other: Some(id("7")),
            kept: vec![id("a")],
            files: vec![Stand { of: KeptFrom::Solving, id: id("6"), beside: vec![id("1"), id("b")] }],
            solves: vec![Solve {
                at: "merge/-".into(),
                stages: id("8"),
                held: id("6"),
                files: vec![(RepoPath::new("a b\n").unwrap(), Some((0o100_755, id("9")))), (RepoPath::new("c").unwrap(), None)],
            }],
        }
    }

    #[test]
    fn what_is_written_is_read() {
        let full = record();
        assert_eq!(Record::read(&full.write()), Some(full.clone()));
        assert_eq!(full.holds().len(), 7);
        assert_eq!(full.state(), UndoState::Ready);
        let kept = Record { moves: Vec::new(), index: None, stash: None, settings: Vec::new(), ..full.clone() };
        assert_eq!(kept.state(), UndoState::Ready);
        assert_eq!(Record { solves: Vec::new(), ..kept }.state(), UndoState::OnlyKept);
        assert_eq!(Record { finished: false, ..full }.state(), UndoState::Unfinished);
        for (takes, _) in TAKES {
            let one = Record { takes: *takes, ..record() };
            assert_eq!(Record::read(&one.write()).unwrap().takes, *takes);
        }
        for (of, _) in FROM {
            let mut one = Record { head: record().away, ..record() };
            one.files[0] = Stand { of: *of, beside: Vec::new(), ..one.files[0].clone() };
            assert_eq!(Record::read(&one.write()), Some(one));
        }
    }

    #[test]
    fn one_that_is_closed_keeps_everything() {
        let mut closed = record();
        let held: Vec<_> = Record { solves: Vec::new(), ..record() }.holds().into_iter().cloned().collect();
        let stands = closed.stands();
        assert_eq!(
            stands.iter().map(|stand| stand.of).collect::<Vec<_>>(),
            [KeptFrom::Staged, KeptFrom::Stashed, KeptFrom::PutAway, KeptFrom::Solving]
        );
        assert_eq!(stands[0].beside, [closed.moves[0].before.clone().unwrap()]);
        closed.close();
        let sorted = |mut ids: Vec<ObjectId>| {
            ids.sort();
            ids
        };
        assert_eq!(sorted(closed.holds().into_iter().cloned().collect()), sorted(held));
        assert_eq!((closed.stands(), closed.state()), (stands, UndoState::OnlyKept), "and it is still known what each is");
        assert_eq!(Record::read(&closed.write()), Some(closed));
    }

    #[test]
    fn an_operation_is_known_by_more_than_where_it_began() {
        let id = |digit: &str| ObjectId::parse(&digit.repeat(40)).unwrap();
        let main = BranchName::new("main").unwrap();
        let mut merge = Record { takes: Takes::Merge, other: Some(id("2")), ..record() };
        merge.moves = vec![Move { name: Some(main.to_ref()), before: Some(id("1")), after: None }];
        let waits = |kind, other| Operation { kind, branch: Some(main.clone()), other: Some(id(other)), before: Some(id("1")), step: None };
        assert!(merge.is_of(&waits(OperationKind::Merge, "2")));
        assert!(!merge.is_of(&waits(OperationKind::Merge, "3")));
        assert!(!merge.is_of(&waits(OperationKind::Rebase, "2")));
        assert!(!merge.is_of(&Operation { before: Some(id("4")), ..waits(OperationKind::Merge, "2") }));
        assert!(!merge.is_of(&Operation { branch: BranchName::new("side").ok(), ..waits(OperationKind::Merge, "2") }));
        let pick = Record { takes: Takes::CherryPick, ..merge };
        assert!(pick.is_of(&waits(OperationKind::CherryPick, "3")), "the next of several commits");
    }

    #[test]
    fn what_a_later_version_wrote_is_left_alone() {
        for text in ["", "x", TITLE, &format!("{TITLE}\n\ntakes magic\n"), &format!("{}later 1\n", record().write())] {
            assert_eq!(Record::read(text), None, "{text:?}");
        }
    }

    proptest! {
        #[test]
        fn nothing_breaks_it(text in "[ -~\n]{0,80}", bytes in proptest::collection::vec(any::<u8>(), 0..20)) {
            let _ = Record::read(&format!("{TITLE}\n\ntakes commit\n{text}"));
            if !bytes.is_empty() {
                prop_assert_eq!(unhex(&bytes::hex(&bytes)), Some(bytes));
            }
        }
    }
}
