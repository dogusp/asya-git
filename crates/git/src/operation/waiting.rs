//! What waits for the user: going on with it, leaving a commit out, giving it up.
//!
//! It does not matter who began it, this app or a terminal.
//! *Can lose*: what was solved so far, when it is given up or a commit is left out. That is behind an [`Undo`](super::Undo) that only keeps.

use asya_for_git_model::{Failure, FailureKind, ObjectId, Operation, OperationKind, RepoPath, Status, Tracking};

use super::{
    Control, Course, Joined, Takes,
    keep::{Kept, Record},
};
use crate::{Repository, run::Output};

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
        let files = tracked(&status, |change| change.staged || all);
        let before = course.staged_tree().await?;
        course.take_from_disk(None, &files).await?;
        if course.staged_tree().await? != before {
            kept.record.kept.push(before);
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
    /// `ChangedMeanwhile` if nothing of that kind waits.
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
        let kept = course.record_of(&status, &operation).await?;
        course.keep_solutions(&status, &operation).await?;
        course.go_on()?;
        let (command, _message) = course.with_message(course.command(name).option("--skip"), &kept)?;
        let ended = course.hooked(command).await;
        let other = operation.other.or(operation.before).ok_or_else(|| Failure::new(FailureKind::ChangedMeanwhile))?;
        course.still_waits(&ended).await?;
        course.settle(kept, ended, operation.kind, &other, &[]).await
    }

    /// Gives it up: the branch is where it was before. What was solved so far is kept, and the answer is the number under which.
    ///
    /// # Errors
    /// `ChangedMeanwhile` if nothing waits, `WouldOverwrite` if new files stand where old ones come back.
    pub async fn give_up(&self, control: &Control) -> Result<Option<u64>, Failure> {
        let course = Course::begin(self, control).await?;
        let status = course.status().await?;
        let operation = driven(&status)?;
        if let (Some(now), Some(before)) = (status.head.commit(), &operation.before) {
            course.nothing_in_the_way(Some(now), before).await?;
        }
        let own = course.unfinished().await?.filter(|kept| is_of(kept, &operation));
        let kept = course.keep_solutions(&status, &operation).await?;
        course.go_on()?;
        if operation.kind != OperationKind::Rebase {
            // `reset --merge`, which git does here, stops at a file that was changed after it was staged. It is kept by now.
            course.take_from_disk(None, &tracked(&status, |change| change.staged || change.conflict.is_some())).await?;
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
                let (command, _space) = self.with_message(self.command("rebase").option("--continue"), kept)?;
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
        self.hooked(self.command(name).option("--continue")).await
    }

    /// The record that was made when it began, or one for what began in a terminal.
    async fn record_of(&self, status: &Status, operation: &Operation) -> Result<Kept, Failure> {
        if let Some(own) = self.unfinished().await?.filter(|kept| is_of(kept, operation)) {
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
        self.keep(record).await
    }

    /// Everything that was solved so far, and commits that were made on the way.
    async fn keep_solutions(&self, status: &Status, operation: &Operation) -> Result<Option<u64>, Failure> {
        let files = tracked(status, |_| true);
        let own_commits: Option<&ObjectId> = status.head.commit().filter(|now| operation.before.as_ref() != Some(now));
        if files.is_empty() && own_commits.is_none() {
            return Ok(None);
        }
        let mut record = Record::new(self, Takes::Abort);
        if !files.is_empty() {
            record.kept.push(self.tree_with_disk(&files).await?);
            // What is staged can be another version than the one on the disk. Files in conflict have none.
            let staged = self.tree_with_disk(&conflicts(status)).await?;
            if !record.kept.contains(&staged) {
                record.kept.push(staged);
            }
        }
        record.kept.extend(own_commits.cloned());
        record.finished = true;
        Ok(Some(self.keep(record).await?.number))
    }
}

/// Whether a record was made for what waits now. An older one can be left from an operation that somebody ended in a terminal.
fn is_of(kept: &Kept, operation: &Operation) -> bool {
    kept.record.moves.first().is_some_and(|moved| moved.before == operation.before)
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
fn tracked(status: &Status, wanted: impl Fn(&asya_for_git_model::Change) -> bool) -> Vec<RepoPath> {
    let known = status.changes.iter().filter(|change| change.tracking == Tracking::Tracked && wanted(change));
    known.flat_map(|change| std::iter::once(change.path.clone()).chain(change.from.clone())).collect()
}
