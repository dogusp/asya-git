//! What waits for the user: going on with it, leaving a commit out, giving it up.
//!
//! It does not matter who began it, this app or a terminal.
//! *Can lose*: what was solved so far, when it is given up or a commit is left out. That is behind an [`Undo`](super::Undo) that only keeps.

use asya_for_git_model::{Change, Failure, FailureKind, ObjectId, Operation, OperationKind, RepoPath, Status, Tracking};

use super::{
    Control, Course, Joined, KeptFrom, NO_FOLDER_RENAMES, Takes,
    keep::{Kept, Record, Stand},
};
use crate::{Repository, bytes, run::Output};

impl Repository {
    /// Goes on after everything was solved. What stands in the files now is what is taken. A `message` is for the commit that waits; without it, and in a rebase,
    /// where every commit has its own, it stays as git has prepared it.
    ///
    /// # Errors
    /// `Conflicts` if files are not solved yet, `ChangedMeanwhile` if nothing waits.
    pub async fn go_on(&self, message: Option<&str>, hooks: bool, control: &Control) -> Result<Joined, Failure> {
        let course = Course::begin(self, control).await?;
        let status = course.status().await?;
        let operation = driven(&status)?;
        let conflicts = conflicts(&status);
        if !conflicts.is_empty() {
            return Err(Failure::new(FailureKind::Conflicts(conflicts)));
        }
        let mut kept = course.record_of(&status, &operation).await?;
        // Somebody may have worked on a file after it was marked as solved. In a rebase git wants everything that changed.
        let all = operation.kind == OperationKind::Rebase;
        // What is staged of a submodule is the commit that is wanted. Its folder is still at the old one, and nobody has to bring it along before.
        let is_wanted = |change: &&Change| change.tracking == Tracking::Tracked && change.submodule.is_none() && (change.staged || all);
        // Git calls a file deleted if this system can't have its name, and that was nobody's wish: what is staged of it is taken.
        let can_be_here = |file: &&RepoPath| !bytes::has_no_such_name(file);
        let changes = status.changes.iter().filter(is_wanted).filter(|change| can_be_here(&&change.path));
        let before = course.staged_tree().await?;
        course.take_changes(None, changes.map(|change| (&change.path, change.from.as_ref().filter(can_be_here), change.kind))).await?;
        if course.staged_tree().await? != before {
            kept.record.files.push(Stand { of: KeptFrom::Staged, id: before, beside: sides(&status, &operation) });
            course.rewrite_record(&mut kept).await?;
        }
        course.go_on()?;
        let ended = course.carry_on(&operation, message, hooks, &kept).await;
        let other = operation.other.or(operation.before).ok_or_else(|| Failure::new(FailureKind::ChangedMeanwhile))?;
        course.still_waits(&ended).await?;
        course.settle(kept, ended, operation.kind, &other, &[]).await
    }

    /// Leaves out the commit that waits, in a rebase or among several that are copied or taken back.
    ///
    /// # Errors
    /// `ChangedMeanwhile` if nothing of that kind waits, `WouldOverwrite` if files that nothing keeps stand where a file comes back.
    pub async fn skip(&self, control: &Control) -> Result<Joined, Failure> {
        let course = Course::begin(self, control).await?;
        let status = course.status().await?;
        let operation = driven(&status)?;
        let name = match operation.kind {
            OperationKind::Rebase => "rebase",
            OperationKind::CherryPick => "cherry-pick",
            OperationKind::Revert => "revert",
            _ => return Err(Failure::new(FailureKind::ChangedMeanwhile)),
        };
        course.nothing_beside(&status).await?;
        let kept = course.record_of(&status, &operation).await?;
        course.keep_solutions(&status, &operation, None).await?;
        course.go_on()?;
        let (command, _message) = course.with_message(course.command(name).setting(NO_FOLDER_RENAMES).option("--skip"), &kept)?;
        let ended = course.hooked(command).await;
        let other = operation.other.or(operation.before).ok_or_else(|| Failure::new(FailureKind::ChangedMeanwhile))?;
        course.still_waits(&ended).await?;
        course.settle(kept, ended, operation.kind, &other, &[]).await
    }

    /// Gives it up: the branch is where it was before. What was solved so far is kept, and the answer is the number under which.
    ///
    /// # Errors
    /// `ChangedMeanwhile` if nothing waits, `WouldOverwrite` if new files, also ignored ones, stand where old ones come back.
    pub async fn give_up(&self, control: &Control) -> Result<Option<u64>, Failure> {
        let course = Course::begin(self, control).await?;
        let status = course.status().await?;
        let operation = driven(&status)?;
        if let (Some(now), Some(before)) = (status.head.commit(), &operation.before) {
            course.nothing_in_the_way(Some(now), before).await?;
        }
        course.nothing_beside(&status).await?;
        let own = course.unfinished(&operation).await?;
        let kept = course.keep_solutions(&status, &operation, own.as_ref()).await?;
        course.go_on()?;
        if operation.kind != OperationKind::Rebase {
            // `reset --merge`, which git does here, stops at a file that was changed after it was staged. It is kept by now. Files in conflict it takes back in
            // any state (git-reset(1)), and if they were staged too and this ended here, they would count as solved with the marks in them.
            let mut staged = tracked(&status, |change| change.staged && change.conflict.is_none());
            // Of a name that this system can't have nothing stands on the disk, and nothing was changed there.
            staged.retain(|file| !bytes::has_no_such_name(file));
            course.take_from_disk(None, &staged).await?;
        }
        course.back_out(operation.kind).await?;
        if let Some(own) = own {
            course.forget(&own).await?;
        }
        Ok(kept)
    }
}

impl Course<'_> {
    /// Stopped is not given up: what was solved stays and waits.
    async fn still_waits(&self, ended: &Result<Output, Failure>) -> Result<(), Failure> {
        let cancelled = matches!(ended, Err(failure) if failure.kind == FailureKind::Cancelled);
        if cancelled && self.status().await?.operation.is_some() { Err(Failure::new(FailureKind::Cancelled)) } else { Ok(()) }
    }

    async fn carry_on(&self, operation: &Operation, message: Option<&str>, hooks: bool, kept: &Kept) -> Result<Output, Failure> {
        let commit = || {
            let command = self.command("commit");
            let command = if hooks { command } else { command.option("--no-verify") };
            match message {
                Some(message) => command.options(&["--file=-", "--cleanup=whitespace"]).input(message.into()),
                // There is no editor (`GIT_EDITOR=:`), but git cleans the message as if there had been one: its own remarks go.
                None => command,
            }
        };
        let (name, own_commit) = match operation.kind {
            OperationKind::Rebase => {
                let command = self.command("rebase").setting(NO_FOLDER_RENAMES).option("--continue");
                let (command, _space) = self.with_message(command, kept)?;
                return self.hooked(command).await;
            }
            OperationKind::CherryPick => ("cherry-pick", message.is_some() || !hooks),
            OperationKind::Revert => ("revert", message.is_some() || !hooks),
            _ => return self.hooked(commit()).await,
        };
        if own_commit {
            let ended = self.hooked(commit()).await?;
            // If that was the last one, nothing waits any more.
            if self.status().await?.operation.is_none() {
                return Ok(ended);
            }
        }
        self.hooked(self.command(name).setting(NO_FOLDER_RENAMES).option("--continue")).await
    }

    /// The record that was made when it began, or one for what began in a terminal.
    async fn record_of(&self, status: &Status, operation: &Operation) -> Result<Kept, Failure> {
        if let Some(own) = self.unfinished(operation).await? {
            return Ok(own);
        }
        let takes = match operation.kind {
            OperationKind::Rebase => Takes::Rebase,
            OperationKind::CherryPick => Takes::CherryPick,
            OperationKind::Revert => Takes::Revert,
            OperationKind::Squash => Takes::SquashMerge,
            _ => Takes::Merge,
        };
        let branch = operation.branch.as_ref().or(status.head.branch()).map(asya_for_git_model::BranchName::to_ref);
        let mut record = Record::new(self, takes).moving(branch, operation.before.clone(), None);
        record.follow = operation.before.is_some();
        record.other = operation.other.clone();
        self.keep(record).await
    }

    /// Git resets the files on the way back. What it would take away and what nothing keeps has to be somewhere else first.
    async fn nothing_beside(&self, status: &Status) -> Result<(), Failure> {
        let files = self.beside_changes(status, false).await?;
        if files.is_empty() { Ok(()) } else { Err(Failure::new(FailureKind::WouldOverwrite(files))) }
    }

    /// Everything that was solved so far, and commits that were made on the way. `own` is the record that goes afterwards: what it kept stays.
    async fn keep_solutions(&self, status: &Status, operation: &Operation, own: Option<&Kept>) -> Result<Option<u64>, Failure> {
        // A file counts as deleted if this system can't have its name. That alone is no work of anybody, but what is staged of it is.
        let files = tracked(status, |change| change.staged || change.conflict.is_some() || !bytes::has_no_such_name(&change.path));
        let own_commits: Option<&ObjectId> = status.head.commit().filter(|now| operation.before.as_ref() != Some(now));
        let (before, stands) = own.map_or((&[][..], &[][..]), |own| (&own.record.kept[..], &own.record.files[..]));
        if files.is_empty() && own_commits.is_none() && before.is_empty() && stands.is_empty() {
            return Ok(None);
        }
        let mut record = Record::new(self, Takes::Abort);
        record.kept.extend_from_slice(before);
        record.files.extend_from_slice(stands);
        if !files.is_empty() {
            let disk = self.tree_with_disk(&files).await?;
            // What is staged can be another version than the one on the disk. Files in conflict have none.
            let staged = self.tree_with_disk(&conflicts(status)).await?;
            let beside = sides(status, operation);
            if staged != disk && !record.files.iter().any(|stand| stand.id == staged) {
                record.files.push(Stand { of: KeptFrom::Staged, id: staged, beside: beside.clone() });
            }
            record.files.push(Stand { of: KeptFrom::GivingUp, id: disk, beside });
        }
        record.kept.extend(own_commits.cloned());
        record.finished = true;
        Ok(Some(self.keep(record).await?.number))
    }
}

/// What is as one of them has it is the work of nobody here: the commit that is checked out, and in a merge the one that comes in.
fn sides(status: &Status, operation: &Operation) -> Vec<ObjectId> {
    let comes_in = operation.other.as_ref().filter(|_| matches!(operation.kind, OperationKind::Merge | OperationKind::Squash));
    status.head.commit().into_iter().chain(comes_in).cloned().collect()
}

/// What waits and can be driven from here.
fn driven(status: &Status) -> Result<Operation, Failure> {
    let operation = status.operation.clone().ok_or_else(|| Failure::new(FailureKind::ChangedMeanwhile))?;
    if matches!(operation.kind, OperationKind::Bisect | OperationKind::ApplyMail) {
        return Err(Failure::with_details(FailureKind::Unknown, "This was begun elsewhere and is ended there."));
    }
    Ok(operation)
}

fn conflicts(status: &Status) -> Vec<RepoPath> {
    status.conflicts().map(|change| change.path.clone()).collect()
}

/// Files with changes that Git knows, with the old names of those that have a new one.
fn tracked(status: &Status, wanted: impl Fn(&Change) -> bool) -> Vec<RepoPath> {
    let known = status.changes.iter().filter(|change| change.tracking == Tracking::Tracked && wanted(change));
    known.flat_map(|change| [Some(&change.path), change.from.as_ref()]).flatten().cloned().collect()
}
