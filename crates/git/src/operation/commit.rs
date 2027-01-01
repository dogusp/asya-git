//! Making a commit, changing the last one, and undoing it.
//!
//! *Can lose*: what is staged of the files that go in, if it differs from them; and the old commit of an amend. Both are behind an [`Undo`](super::Undo).
//! *Cut off*: the commit is there or it is not. The user's index and files are untouched until it is.

use std::{collections::HashMap, time::SystemTime};

use asya_for_git_diff::{PatchError, stage_patch};
use asya_for_git_model::{
    BranchName, ChangeKind, Chosen, CommitText, Failure, FailureKind, ObjectId, RepoPath, Revision, Status, Tracking,
};

use super::{Control, Course, Takes, branch_of, keep::Record, landing::Made, nothing_waits};
use crate::{Looked, ReadDiff, Repository, Wanted, bytes, run::Words};

/// What of a file goes in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    /// All of it, as it stands on the disk when the commit is made.
    Whole,
    /// Chosen lines of the diffs that were shown, for each hunk the places of its lines, as in [`Chosen::Lines`].
    Lines(Vec<(ReadDiff, Vec<Vec<usize>>)>),
}

/// A file that goes in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picked {
    /// The file.
    pub file: Wanted,
    /// How much of it.
    pub part: Part,
}

/// A commit that is wanted.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "each is a check box of its own")]
pub struct Commit {
    /// Its message.
    pub text: CommitText,
    /// What goes in. Everything else stays as it is, staged or not.
    pub files: Vec<Picked>,
    /// How the files that go in whole stood on the disk when the user saw them. If one of them is another by now, or something else became of it, nothing is done. Without it they go in
    /// as they stand when the commit is made.
    pub looked: Option<Looked>,
    /// The branch the user saw it go to. None if no branch was checked out.
    pub on: Option<BranchName>,
    /// The newest commit as the user saw it. None in a repository without one.
    pub seen: Option<ObjectId>,
    /// It takes the place of the newest commit.
    pub amend: bool,
    /// A line with the user's name says that they may give it away (`Signed-off-by`).
    pub sign_off: bool,
    /// The hooks that could refuse it run.
    pub hooks: bool,
    /// It may have no change in it.
    pub empty: bool,
}

/// A commit that was made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Committed {
    /// Its id.
    pub id: ObjectId,
    /// Takes it back.
    pub undo: u64,
    /// The commit is there, but the index could not be brought up to it: the files in it look changed until that is done, as with
    /// [`Repository::unstage`]. Mostly another program holds a lock.
    pub index_behind: Option<Failure>,
}

impl Repository {
    /// Makes a commit of the files and lines that were chosen, whatever is staged.
    ///
    /// # Errors
    /// `ChangedMeanwhile` if another branch is checked out or the branch is not where the user saw it, a file with chosen lines is not the one shown or a deleted one is back as it was, or a file is not as [`Commit::looked`] has it, `Conflicts` while a merge waits
    /// ([`go_on`](Self::go_on) finishes it), `NothingToCommit`, `NoIdentity`, `Hook`, `Signing`. Nothing was changed then.
    pub async fn commit(&self, wanted: &Commit, control: &Control) -> Result<Committed, Failure> {
        Course::begin(self, control).await?.commit(wanted).await
    }

    /// Undoes the newest commit of the branch the user saw, or of no branch. Its changes stay in the files and stand in the index.
    ///
    /// # Errors
    /// `ChangedMeanwhile` if `on` is not checked out or `seen` is not the newest commit any more, `Conflicts` while a merge or the like waits.
    pub async fn undo_commit(&self, on: Option<&BranchName>, seen: &ObjectId, control: &Control) -> Result<u64, Failure> {
        let course = Course::begin(self, control).await?;
        let status = course.branch_as_seen(on, Some(seen)).await?;
        nothing_waits(&status)?;
        let branch = branch_of(&status.head);
        let before = self.parents(seen).await?.into_iter().next();
        if before.is_none() {
            // Git writes no parents at the end of a shallow history either, and `HEAD` without a branch can't stand at nothing.
            let known = self.command("cat-file").option("commit").value(&Words(seen.as_str())).done().await?;
            let header = known.stdout.split(|&byte| byte == b'\n').take_while(|line| !line.is_empty());
            if branch.is_none() || header.into_iter().any(|line| line.starts_with(b"parent ")) {
                return Err(Failure::with_details(FailureKind::ContentMissing, "The commit before this one is not here."));
            }
        }
        let kept = course.keep(Record::new(&course, Takes::Undo).moving(branch, Some(seen.clone()), None)).await?;
        if let Err(failure) = course.head_to(Some(seen), before.as_ref(), false).await {
            course.forget(&kept).await?;
            return Err(failure);
        }
        course.finish(kept).await
    }

    /// Takes these files out of the index, so that it says of them what the last commit says. The files themselves stay.
    ///
    /// # Errors
    /// If git fails or another program holds the lock.
    pub async fn unstage(&self, files: &[RepoPath], control: &Control) -> Result<(), Failure> {
        let course = Course::begin(self, control).await?;
        nothing_waits(&course.status().await?)?;
        let head = course.at(None).await?;
        let entries = course.entries(head.as_ref(), files).await?;
        // Files that are taken out one after the other go back together, and so they take one place among those that can be taken back.
        let staged = course.staged_tree().await?;
        let newest = course.newest(Takes::Unstage).await?;
        let joined = newest.filter(|kept| kept.record.index.as_ref().is_some_and(|(_, after)| after.as_ref() == Some(&staged)));
        let is_new = joined.is_none();
        let kept = match joined {
            Some(kept) => kept,
            None => course.keep_index(Takes::Unstage).await?,
        };
        if let Err(failure) = course.put_entries(&entries).await {
            if is_new {
                course.forget(&kept).await?;
            }
            return Err(failure);
        }
        course.finish(kept).await?;
        Ok(())
    }
}

impl Course<'_> {
    /// A record of what is staged, for an operation that moves nothing else.
    pub(super) async fn keep_index(&self, takes: Takes) -> Result<super::keep::Kept, Failure> {
        let mut record = Record::new(self, takes);
        record.index = Some((self.staged_tree().await?, None));
        record.head = self.at(None).await?;
        self.keep(record).await
    }

    async fn commit(&self, wanted: &Commit) -> Result<Committed, Failure> {
        let status = self.branch_as_seen(wanted.on.as_ref(), wanted.seen.as_ref()).await?;
        nothing_waits(&status)?;
        if wanted.amend && wanted.seen.is_none() {
            return Err(Failure::new(FailureKind::NothingToCommit));
        }
        let old_parents = match &wanted.seen {
            Some(seen) if wanted.amend => self.repository.parents(seen).await?,
            seen => seen.iter().cloned().collect(),
        };

        let own = self.own_index().await?;
        let staged = self.tree_of(&own).await?;
        self.reset_index(&own, wanted.seen.as_ref()).await?;
        let fresh = fresh_kinds(&status);
        let mut whole = Vec::new();
        for Picked { file, .. } in wanted.files.iter().filter(|picked| picked.part == Part::Whole) {
            let now = fresh.get(&(&file.path, file.untracked)).or_else(|| fresh.get(&(&file.path, !file.untracked)));
            if wanted.looked.is_some() && now != Some(&file.kind) {
                return Err(Failure::new(FailureKind::ChangedMeanwhile));
            }
            let kind = match now {
                Some(kind) => *kind,
                // It is back as it was, and the user wanted it gone.
                None if file.kind == ChangeKind::Deleted => return Err(Failure::new(FailureKind::ChangedMeanwhile)),
                None => file.kind,
            };
            whole.push((&file.path, file.from.as_ref(), kind));
            // It changed so much since that git takes it for a new file, and what the user saw as its old name for a deleted one. Both belong to what was chosen.
            let old = file.from.as_ref().filter(|_| file.kind == ChangeKind::Renamed && kind != ChangeKind::Renamed);
            if let Some(old) = old.filter(|old| fresh.get(&(*old, false)) == Some(&ChangeKind::Deleted)) {
                whole.push((old, None, ChangeKind::Deleted));
            }
        }
        self.take_changes(Some(&own), whole.into_iter()).await?;
        for picked in &wanted.files {
            let Part::Lines(parts) = &picked.part else { continue };
            for (diff, lines) in parts {
                self.stage_lines(&own, picked, diff, lines).await?;
            }
        }
        // After they were read: what stands in the index is what was seen then.
        if let Some(looked) = &wanted.looked
            && self.repository.look_at(&looked.files()).await? != *looked
        {
            return Err(Failure::new(FailureKind::ChangedMeanwhile));
        }
        self.go_on()?;

        let mut record = Record::new(self, if wanted.amend { Takes::Amend } else { Takes::Commit });
        record = record.moving(branch_of(&status.head), wanted.seen.clone(), None);
        record.index = Some((staged, None));
        // Reading large files takes a while.
        self.is_still_on(wanted.on.as_ref(), wanted.seen.as_ref()).await?;
        let kept = self.keep(record).await?;
        let (planned, since) = (self.tree_of(&own).await?, SystemTime::now());
        let command = own.with(self.command("commit")).options(&["--file=-", "--cleanup=whitespace"]).input(wanted.text.message().into());
        let choices = [
            (wanted.amend, "--amend"),
            (wanted.sign_off, "--signoff"),
            (!wanted.hooks, "--no-verify"),
            // One that takes the place of an empty one is empty again.
            (wanted.empty || wanted.amend, "--allow-empty"),
        ];
        let command = choices.into_iter().filter(|(chosen, _)| *chosen).fold(command, |command, (_, option)| command.option(option));
        let ended = self.hooked(command).await;

        let made = Made { trees: [planned, self.tree_of(&own).await?], since, is_done: ended.is_ok() };
        // Of the branch it was for: another one may be checked out by now.
        let now = self.at(branch_of(&status.head).as_ref()).await?;
        let Some(top) = now.filter(|now| wanted.seen.as_ref() != Some(now)) else {
            // Whatever git said in the end: it can have been stopped right after the commit was there.
            let kind = if self.landed_elsewhere(wanted, &old_parents, &made).await? {
                FailureKind::ChangedMeanwhile
            } else {
                FailureKind::NothingToCommit
            };
            self.forget(&kept).await?;
            return Err(ended.err().unwrap_or_else(|| Failure::new(kind)));
        };
        let Some(id) = self.landed(wanted, &old_parents, &top, &made).await? else {
            self.take_off(wanted, &top, &made).await?;
            self.forget(&kept).await?;
            return Err(ended.err().unwrap_or_else(|| Failure::new(FailureKind::ChangedMeanwhile)));
        };
        if wanted.on.is_none() && id == top && self.came_to_a_branch(wanted.seen.as_ref()).await? {
            self.head_to(Some(&id), wanted.seen.as_ref(), false).await?;
            self.forget(&kept).await?;
            return Err(ended.err().unwrap_or_else(|| Failure::new(FailureKind::ChangedMeanwhile)));
        }
        let mut index_behind = self.index_after(wanted.seen.as_ref(), &id).await.err();
        if index_behind.is_none() && id != top {
            index_behind = self.index_follows(&id, &top).await.err();
        }
        // What came on top is newer work, and that is never given up for an undo of this one.
        let undo = self.finish_at(kept, Some(&id)).await?;
        Ok(Committed { id, undo, index_behind })
    }

    async fn stage_lines(
        &self,
        own: &super::index::OwnIndex,
        picked: &Picked,
        diff: &ReadDiff,
        lines: &[Vec<usize>],
    ) -> Result<(), Failure> {
        let changed = || Failure::new(FailureKind::ChangedMeanwhile);
        if diff.file().path != picked.file.path || !diff.lines_can_be_chosen() {
            return Err(changed());
        }
        let patch = stage_patch(diff.file(), &Chosen::Lines(lines.to_vec())).map_err(no_patch)?;
        let Some(patch) = patch else { return Ok(()) };
        // As late as it can be: `git apply` would look for the lines elsewhere in a file that has changed.
        if !self.repository.is_as_seen(diff).await? {
            return Err(changed());
        }
        let command = own.with(self.command("apply")).options(&["--cached", "--whitespace=nowarn", "--no-ignore-whitespace", "-"]);
        // The diff was made against the commit that stands in this index, so it fits unless one of both changed.
        command.input(patch).done().await.map_err(|failure| match failure.kind {
            FailureKind::Unknown => Failure { kind: FailureKind::ChangedMeanwhile, ..failure },
            _ => failure,
        })?;
        Ok(())
    }

    /// Brings the user's index up to a new commit, for the files in it. Everything else that is staged stays so.
    pub(super) async fn index_after(&self, old: Option<&ObjectId>, new: &ObjectId) -> Result<(), Failure> {
        let before = old.map_or_else(|| self.repository.layout().objects.empty_tree(), |old| Revision::Object(old.clone()));
        let changed = self.repository.changed(&[before, Revision::Object(new.clone())], None).await?;
        let names: Vec<_> = changed.into_iter().flat_map(|file| std::iter::once(file.path).chain(file.from)).collect();
        self.put_entries(&self.entries(Some(new), &names).await?).await
    }

    /// Brings the user's index from a commit up to one that a hook made on top of it, with an index of its own. What is staged otherwise by now stays so.
    async fn index_follows(&self, from: &ObjectId, to: &ObjectId) -> Result<(), Failure> {
        let changed = self.repository.changed(&[Revision::Object(from.clone()), Revision::Object(to.clone())], None).await?;
        let names: Vec<_> = changed.into_iter().flat_map(|file| std::iter::once(file.path).chain(file.from)).collect();
        let (before, staged) = (self.entries(Some(from), &names).await?, self.indexed(None, &names).await?);
        let mut after = self.entries(Some(to), &names).await?;
        after.retain(|name, _| before.get(name).cloned().flatten() == staged.get(name).and_then(|staged| staged.entry.clone()));
        self.put_entries(&after).await
    }

    pub(super) async fn commit_tree(&self, commit: &ObjectId) -> Result<ObjectId, Failure> {
        let answer = self.repository.command("rev-parse").option("--verify").value(&Revision::Tree(commit.clone())).done().await?;
        bytes::id(bytes::one_answer(&answer.stdout)).ok_or_else(|| Failure::new(FailureKind::NotFound))
    }
}

/// What became of each file since the user looked: one that was taken out of the index is deleted by now, and a deleted one can be back. A name can stand for two, one
/// that git knows and a new one, so each is found with whether it is new.
fn fresh_kinds(status: &Status) -> HashMap<(&RepoPath, bool), ChangeKind> {
    let changes = status.changes.iter();
    let mut kinds: HashMap<_, _> = changes.map(|change| ((&change.path, change.tracking == Tracking::Untracked), change.kind)).collect();
    for change in status.changes.iter().filter(|change| change.kind == ChangeKind::Renamed) {
        if let Some(from) = &change.from {
            kinds.entry((from, false)).or_insert(ChangeKind::Deleted);
        }
    }
    kinds
}

/// The interface offers no such choice, so what was shown and what is there differ.
pub(super) fn no_patch(error: PatchError) -> Failure {
    Failure::with_details(FailureKind::ChangedMeanwhile, error.to_string())
}
