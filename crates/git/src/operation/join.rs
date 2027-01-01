//! Merging, rebasing, and copying commits or taking them back.
//!
//! *Can lose*: where the branch stood, which is behind an [`Undo`](super::Undo). Files that Git does not know are looked for first, also ignored ones.
//! *Cut off*: git's own way back is taken (`--abort`). If the app was killed, the operation waits in the repository, as after one in a terminal.

use asya_for_git_model::{ChangeKind, Failure, FailureKind, ObjectId, OperationKind, RefName, RepoPath, Revision, Status, Tracking};

use super::{
    Carry, Control, Course, NO_FOLDER_RENAMES, Switch, Takes, branch_of, busy,
    keep::{Kept, Record},
    nothing_waits,
};
use crate::{
    MergePreview, Repository, bytes,
    bytes::Malformed,
    run::{Command, Output, Raw},
};

/// How a branch is merged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MergeKind {
    /// As the user's configuration says (`merge.ff`): the branch goes forward if it has no commits of its own, else a merge is made.
    Merge,
    /// It only goes forward.
    FastForward,
    /// All that comes in becomes one ordinary commit.
    Squash,
}

/// What a merge would do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ahead {
    /// Commits only here.
    pub ahead: u32,
    /// Commits that come in.
    pub behind: u32,
    /// What comes of it.
    pub preview: MergePreview,
    /// Files that Git does not know, ignored ones too, and that stand where some come in or are written for the user to decide.
    pub in_the_way: Vec<RepoPath>,
}

/// How it ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Joined {
    /// There was nothing to do.
    UpToDate,
    /// It is done.
    Done {
        /// Takes it back.
        undo: u64,
    },
    /// It waits for the user, to go on ([`Repository::go_on`]), leave a commit out or give it up.
    Stopped {
        /// The files that have to be solved.
        conflicts: Vec<RepoPath>,
        /// Why it stopped, if not for a conflict: `NothingToCommit` if nothing is left of a commit, a hook, a signature.
        why: Option<Failure>,
    },
}

impl Repository {
    /// Looks at what a merge of `other` would do, without doing it.
    ///
    /// # Errors
    /// `NotFound` if there is no such commit.
    pub async fn look_ahead(&self, other: &Revision) -> Result<Ahead, Failure> {
        let control = Control::default();
        let course = Course { repository: self, control: &control, _turn: None };
        let other = course.commit_of(other).await?;
        let head = course.at(None).await?.ok_or_else(|| Failure::new(FailureKind::NothingToCommit))?;
        let (ahead, behind) = self.ahead_behind(&Revision::Object(head.clone()), &Revision::Object(other.clone())).await?;
        // By this name, as it can become a part of the name of a file: where one side has a folder, the file of the other is written as `name~HEAD`.
        let preview = self.merge_preview(&Revision::Head, &Revision::Object(other.clone())).await?;
        let in_the_way = course.in_the_way_of_merge(&head, &other, &preview).await?;
        Ok(Ahead { ahead, behind, preview, in_the_way })
    }

    /// Merges a branch, by the full name of its ref, which has to stand at the commit the user saw.
    ///
    /// # Errors
    /// `ChangedMeanwhile` if it does not, `WouldOverwrite`, `BehindRemote` if it should only go forward and can't, `Conflicts` while something else waits. Nothing was
    /// changed then.
    pub async fn merge(
        &self,
        other: &RefName,
        seen: &ObjectId,
        kind: MergeKind,
        hooks: bool,
        control: &Control,
    ) -> Result<Joined, Failure> {
        let course = Course::begin(self, control).await?;
        if course.commit_of(&Revision::Ref(other.clone())).await? != *seen {
            return Err(Failure::new(FailureKind::ChangedMeanwhile));
        }
        let name = match (other.as_bytes().strip_prefix(b"refs/heads/"), other.as_bytes().strip_prefix(b"refs/remotes/")) {
            (Some(name), _) => [&b"branch '"[..], name, b"'"].concat(),
            (_, Some(name)) => [&b"remote-tracking branch '"[..], name, b"'"].concat(),
            _ => [&b"commit '"[..], other.as_bytes(), b"'"].concat(),
        };
        let takes = if kind == MergeKind::Squash { Takes::SquashMerge } else { Takes::Merge };
        course.merge(seen, &name, kind, hooks, takes).await
    }

    /// Makes the commits of the branch that is checked out again after `onto`.
    ///
    /// # Errors
    /// `WouldOverwrite` if files have changes, unless `rebase.autoStash` is set; `Conflicts` while something else waits.
    pub async fn rebase(&self, onto: &Revision, control: &Control) -> Result<Joined, Failure> {
        let course = Course::begin(self, control).await?;
        let onto = course.commit_of(onto).await?;
        course.rebase(&onto, false, Takes::Rebase).await
    }

    /// Copies commits, in this order, to what is checked out or to another branch, which is checked out then and stays so.
    ///
    /// # Errors
    /// `WouldOverwrite`, `Conflicts` while something else waits, and those of [`switch`](Self::switch).
    pub async fn cherry_pick(
        &self,
        commits: &[ObjectId],
        onto: Option<(&asya_for_git_model::BranchName, Carry)>,
        control: &Control,
    ) -> Result<Joined, Failure> {
        let course = Course::begin(self, control).await?;
        let Some((onto, carry)) = onto else { return course.pick(commits, OperationKind::CherryPick).await };
        let before = course.status().await?.head;
        let (switched, old) = course.switch(&Switch::Branch(onto.clone()), carry).await?;
        let ended = course.pick(commits, OperationKind::CherryPick).await;
        if ended.is_ok() {
            // The copying is what the user asked for, and it is done. If the old stash can't be dropped, it is still in the list.
            course.drop_replaced(old).await;
        }
        if let (Err(_), Some(commit)) = (&ended, before.commit()) {
            // Nothing was copied, so the user is where they were.
            let back = before.branch().map_or_else(|| Switch::Commit(commit.clone()), |name| Switch::Branch(name.clone()));
            // It could not be stopped again by the same word.
            let control = Control::default();
            let back_course = Course { repository: self, control: &control, _turn: None };
            back_course.switch(&back, Carry::Bring).await?;
            if let Some(stash) = switched.stash {
                back_course.stash_back(&stash).await?;
            }
        }
        ended
    }

    /// Makes commits that take back others, the newest first.
    ///
    /// # Errors
    /// `WouldOverwrite`, `Conflicts` while something else waits.
    pub async fn revert(&self, commits: &[ObjectId], control: &Control) -> Result<Joined, Failure> {
        Course::begin(self, control).await?.pick(commits, OperationKind::Revert).await
    }
}

impl Course<'_> {
    async fn in_the_way_of_merge(&self, ours: &ObjectId, theirs: &ObjectId, preview: &MergePreview) -> Result<Vec<RepoPath>, Failure> {
        self.in_the_way(Some(ours), brought(preview, theirs)).await
    }

    pub(super) async fn merge(&self, other: &ObjectId, name: &[u8], kind: MergeKind, hooks: bool, takes: Takes) -> Result<Joined, Failure> {
        let status = self.status().await?;
        nothing_waits(&status)?;
        let branch = branch_of(&status.head);
        let Some(head) = status.head.commit().cloned() else {
            // Nothing was committed yet, so there is nothing to join: the branch begins with what comes.
            self.bring_files(None, other).await?;
            self.nothing_in_the_way(None, other).await?;
            let kept = self.keep(Record::new(self, takes).moving(branch.clone(), None, None)).await?;
            let ended = self.hooked(self.command("merge").options(&["--ff-only", "--no-edit"]).value(other)).await;
            return self.settle(kept, ended, OperationKind::Merge, other, &busy(&status)).await;
        };
        let (ours, theirs) = (Revision::Object(head.clone()), Revision::Object(other.clone()));
        let (ahead, behind) = self.repository.ahead_behind(&ours, &theirs).await?;
        if behind == 0 {
            return Ok(Joined::UpToDate);
        }
        if kind == MergeKind::FastForward && ahead > 0 {
            return Err(Failure::new(FailureKind::BehindRemote));
        }
        if kind == MergeKind::Squash {
            // What is staged would go into the commit.
            let staged: Vec<_> = status.changes.iter().filter(|change| change.staged).map(|change| change.path.clone()).collect();
            if !staged.is_empty() {
                return Err(Failure::new(FailureKind::WouldOverwrite(staged)));
            }
        }
        if self.puts_aside_itself("merge.autoStash").await? {
            self.can_be_put_aside(&status, false).await?;
            // Git brings them back with the folder renames of a merge, and this merge keeps those. A new file could be carried onto an ignored one.
            let is_new = |kind| matches!(kind, ChangeKind::Added | ChangeKind::Renamed | ChangeKind::Copied);
            let new = status.changes.iter().filter(|change| change.tracking == Tracking::Tracked && is_new(change.kind));
            let new: Vec<_> = new.map(|change| change.path.clone()).collect();
            if !new.is_empty() {
                return Err(Failure::new(FailureKind::WouldOverwrite(new)));
            }
        }
        self.bring_sides(&head, &[(self.parted(&head, other).await?, Some(other.clone()))]).await?;
        let preview = self.repository.merge_preview(&Revision::Head, &theirs).await?;
        let in_the_way = self.in_the_way_of_merge(&head, other, &preview).await?;
        if !in_the_way.is_empty() {
            return Err(Failure::new(FailureKind::WouldOverwrite(in_the_way)));
        }
        let message = self.merge_message(other, name).await?;
        self.go_on()?;

        let mut record = Record::new(self, takes).moving(branch, Some(head), None);
        record.follow = true;
        record.other = Some(other.clone());
        let kept = self.keep(record).await?;
        let command = self.command("merge").option("--progress");
        let command = if hooks { command } else { command.option("--no-verify") };
        let command = match kind {
            MergeKind::Merge => command.options(&["--no-edit", "-m"]).value(&Raw(&message)),
            MergeKind::FastForward => command.option("--ff-only"),
            MergeKind::Squash => command.option("--squash"),
        };
        let mut ended = self.hooked(command.value(other)).await;
        if kind == MergeKind::Squash && ended.is_ok() {
            let command = self.command("commit").option("--no-edit");
            ended = self.hooked(if hooks { command } else { command.option("--no-verify") }).await;
            if matches!(&ended, Err(failure) if failure.kind == FailureKind::NothingToCommit) {
                // All of it is here already, in other commits.
                self.back_out(OperationKind::Squash).await?;
                self.forget(&kept).await?;
                return Ok(Joined::UpToDate);
            }
        }
        let kind = if kind == MergeKind::Squash { OperationKind::Squash } else { OperationKind::Merge };
        // If it is cut off, files that stand as this tree has them are git's.
        self.settle(kept, ended, kind, brought(&preview, other), &busy(&status)).await
    }

    /// The words git itself would take, with the name of the branch and not its commit.
    async fn merge_message(&self, other: &ObjectId, name: &[u8]) -> Result<Vec<u8>, Failure> {
        // A branch at a remote names no other repository; one of ours is said to be of this one.
        let line = [other.as_str().as_bytes(), b"\t\t", name, b"\n"].concat();
        Ok(self.repository.command("fmt-merge-msg").option("--no-log").input(line).done().await?.stdout)
    }

    pub(super) async fn rebase(&self, onto: &ObjectId, merges: bool, takes: Takes) -> Result<Joined, Failure> {
        let status = self.status().await?;
        nothing_waits(&status)?;
        self.clean_enough(&status).await?;
        let head = status.head.commit().cloned().ok_or_else(|| Failure::new(FailureKind::NothingToCommit))?;
        let (ours, theirs) = (Revision::Object(head.clone()), Revision::Object(onto.clone()));
        if self.repository.ahead_behind(&ours, &theirs).await?.1 == 0 {
            return Ok(Joined::UpToDate);
        }
        let commits = self.between(Some(onto), &head).await?;
        self.bring_files(Some(&head), onto).await?;
        self.bring_steps(onto, &commits, false).await?;
        let mut in_the_way = self.in_the_way(Some(&head), onto).await?;
        in_the_way.extend(self.in_the_way_of_steps(&commits, false).await?);
        in_the_way.sort();
        in_the_way.dedup();
        if !in_the_way.is_empty() {
            return Err(Failure::new(FailureKind::WouldOverwrite(in_the_way)));
        }
        self.go_on()?;
        let mut record = Record::new(self, takes).moving(branch_of(&status.head), Some(head), None);
        record.follow = true;
        record.other = Some(onto.clone());
        let kept = self.keep(record).await?;
        let command = self.command("rebase").setting(NO_FOLDER_RENAMES).options(&["--merge", "--no-update-refs", "--no-autosquash"]);
        let command = if merges { command.option("--rebase-merges") } else { command };
        let ended = self.hooked(command.value(onto)).await;
        self.settle(kept, ended, OperationKind::Rebase, onto, &busy(&status)).await
    }

    /// The commits after one, up to another, the oldest first.
    pub(super) async fn between(&self, from: Option<&ObjectId>, to: &ObjectId) -> Result<Vec<ObjectId>, Failure> {
        let command = self.repository.command("rev-list").options(&["--reverse", "--topo-order"]).value(to);
        let command = match from {
            Some(from) => command.value(&crate::run::Words("--not")).value(from),
            None => command,
        };
        let answer = command.done().await?;
        let lines = answer.stdout.split(|&byte| byte == b'\n').filter(|line| !line.is_empty());
        Ok(lines.map(|line| bytes::id(line).ok_or(Malformed("the id of a commit"))).collect::<Result<_, _>>()?)
    }

    async fn pick(&self, commits: &[ObjectId], kind: OperationKind) -> Result<Joined, Failure> {
        let status = self.status().await?;
        nothing_waits(&status)?;
        let head = status.head.commit().cloned().ok_or_else(|| Failure::new(FailureKind::NothingToCommit))?;
        let Some(last) = commits.last() else { return Ok(Joined::UpToDate) };
        // An index with something in it is no ground for either.
        let staged: Vec<_> = status.changes.iter().filter(|change| change.staged).map(|change| change.path.clone()).collect();
        if !staged.is_empty() {
            return Err(Failure::new(FailureKind::WouldOverwrite(staged)));
        }
        let revert = kind == OperationKind::Revert;
        self.bring_steps(&head, commits, revert).await?;
        let in_the_way = self.in_the_way_of_steps(commits, revert).await?;
        if !in_the_way.is_empty() {
            return Err(Failure::new(FailureKind::WouldOverwrite(in_the_way)));
        }
        let mut merges = false;
        for commit in commits {
            merges |= self.repository.parents(commit).await?.len() > 1;
        }
        self.go_on()?;
        let takes = if revert { Takes::Revert } else { Takes::CherryPick };
        let mut record = Record::new(self, takes).moving(branch_of(&status.head), Some(head), None);
        record.follow = true;
        let kept = self.keep(record).await?;
        let command = if revert {
            self.command("revert").option("--no-edit")
        } else {
            // One that was empty from the beginning was meant so.
            self.command("cherry-pick").option("--allow-empty")
        };
        let command = command.setting(NO_FOLDER_RENAMES);
        // Of a merge it is what it brought to its first line that is copied. Git takes this for ordinary commits too (2.21).
        let command = if merges { command.option("--mainline=1") } else { command };
        let ended = self.hooked(commits.iter().fold(command, Command::value)).await;
        self.settle(kept, ended, kind, last, &busy(&status)).await
    }

    /// Reads what came of it. `to` is what was joined and `busy` the files that had changes before.
    pub(super) async fn settle(
        &self,
        mut kept: Kept,
        ended: Result<Output, Failure>,
        kind: OperationKind,
        to: &ObjectId,
        busy: &[RepoPath],
    ) -> Result<Joined, Failure> {
        let mut status = self.status().await?;
        let waits = |status: &Status| {
            status.operation.as_ref().is_some_and(|operation| operation.kind == kind) || status.conflicts().next().is_some()
        };
        if waits(&status) {
            if !matches!(&ended, Err(failure) if failure.kind == FailureKind::Cancelled) {
                return Ok(stopped(&status, ended.err()));
            }
            self.back_out(kind).await?;
            status = self.status().await?;
            if waits(&status) {
                return Ok(stopped(&status, None));
            }
        }
        let moved = kept.record.moves.first().cloned();
        let (name, before) = moved.map_or((None, None), |moved| (moved.name, moved.before));
        let now = self.at(name.as_ref()).await?;
        if now != before {
            // A hook that runs after it can fail, and the word to stop can come too late: it is done all the same.
            if before.is_none() {
                kept.record.follow = false;
            }
            return Ok(Joined::Done { undo: self.finish(kept).await? });
        }
        self.forget(&kept).await?;
        let Err(failure) = ended else { return Ok(Joined::UpToDate) };
        // A file that may not be written stops git in the middle as well.
        if matches!(kind, OperationKind::Merge | OperationKind::Squash) && status.head.commit() == before.as_ref() {
            self.put_back(before.as_ref(), to, busy).await?;
        }
        Err(failure)
    }

    /// Git's own way back.
    pub(super) async fn back_out(&self, kind: OperationKind) -> Result<(), Failure> {
        let command = match kind {
            OperationKind::Merge => self.changing("merge").option("--abort"),
            OperationKind::Rebase => self.changing("rebase").option("--abort"),
            OperationKind::CherryPick => self.changing("cherry-pick").option("--abort"),
            OperationKind::Revert => self.changing("revert").option("--abort"),
            // Nothing says what it was, only the index is in the middle of it.
            OperationKind::Squash => self.changing("reset").option("--merge"),
            OperationKind::Bisect | OperationKind::ApplyMail => {
                return Err(Failure::with_details(FailureKind::Unknown, "This was begun elsewhere and is ended there."));
            }
        };
        command.done().await?;
        Ok(())
    }
}

/// The tree that a merge brings to the files.
fn brought<'a>(preview: &'a MergePreview, theirs: &'a ObjectId) -> &'a ObjectId {
    match preview {
        MergePreview::Clean(tree) | MergePreview::Conflicts { tree, .. } => tree,
        MergePreview::Unrelated => theirs,
    }
}

/// It waits, for the files in conflict or for another reason.
fn stopped(status: &Status, failure: Option<Failure>) -> Joined {
    let conflicts: Vec<_> = status.conflicts().map(|change| change.path.clone()).collect();
    let why = if conflicts.is_empty() {
        let failure = failure.unwrap_or_else(|| Failure::new(FailureKind::NothingToCommit));
        // "The previous cherry-pick is now empty": nothing is staged, so nothing is left of the commit.
        let empty = failure.kind == FailureKind::Unknown && !status.changes.iter().any(|change| change.staged);
        Some(if empty { Failure { kind: FailureKind::NothingToCommit, ..failure } } else { failure })
    } else {
        None
    };
    Joined::Stopped { conflicts, why }
}
