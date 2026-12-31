//! Worktrees: further folders of one repository, each with a branch of its own.
//!
//! *Can lose*: when one is removed, its files, which go to the trash whole, and the commit it stood at and what was staged, which are behind an
//! [`Undo`](super::Undo).
//! *Cut off*: git takes away what it began. A folder in the trash whose entry is still there is shown as missing, and [`Repository::prune_worktrees`] tidies.

use std::path::{Path, PathBuf};

use asya_for_git_model::{BranchName, Failure, FailureKind, ObjectId, Revision, WorktreeState};

use super::{Control, Course, Gone, Takes, clone::free, discard::throw, keep::Record};
use crate::{
    Repository, bytes,
    run::{Folder, Words},
};

/// What a new worktree has checked out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Checkout {
    /// A branch that is there and that no other worktree has out.
    Branch(BranchName),
    /// A new branch.
    New {
        /// Its name.
        name: BranchName,
        /// Where it begins.
        from: Revision,
    },
    /// A commit, without a branch.
    Commit(ObjectId),
}

/// What the user was told before a worktree is removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Leaving {
    /// How many files in it have changes, as [`Repository::uncommitted_in`] said.
    pub uncommitted: usize,
}

/// How removing one ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Removed {
    /// It is gone. The number holds what was checked out and staged.
    Done(u64),
    /// There is no trash for this folder. Nothing was changed; the user has to be asked before [`Gone::ForGood`].
    NoTrash,
    /// Somebody locked it, for this reason. It has to be unlocked first.
    Locked(Option<String>),
}

impl Repository {
    /// Makes a new worktree.
    ///
    /// # Errors
    /// `Exists` if the folder has something in it or there is a branch of the new name, `BranchElsewhere` if another worktree has the branch out.
    pub async fn add_worktree(&self, folder: &Path, checkout: &Checkout, control: &Control) -> Result<(), Failure> {
        let course = Course::begin(self, control).await?;
        free(folder)?;
        let new = match checkout {
            Checkout::New { name, from } => {
                if course.at(Some(&name.to_ref())).await?.is_some() {
                    return Err(Failure::new(FailureKind::Exists(name.to_string())));
                }
                Some((name, course.commit_of(from).await?))
            }
            _ => None,
        };
        let command = course.command("worktree").options(&["add", "--no-guess-remote"]);
        let command = match checkout {
            Checkout::Branch(name) => command.value(&Folder(folder)).value(name),
            Checkout::New { name, from } => command.options(&["--no-track", "-b"]).value(name).value(&Folder(folder)).value(from),
            Checkout::Commit(id) => command.option("--detach").value(&Folder(folder)).value(id),
        };
        let Err(failure) = course.hooked(command).await else { return Ok(()) };
        let is_there =
            self.worktrees().await?.iter().any(|worktree| bytes::real(&worktree.folder) == bytes::real(folder) && folder.is_dir());
        if is_there && failure.kind != FailureKind::Cancelled {
            // `post-checkout` runs last, and git gives its failure as its own.
            return Ok(());
        }
        // Git made the branch before the folder. It has nothing of its own yet.
        if let Some((name, from)) = new.filter(|_| !is_there)
            && course.at(Some(&name.to_ref())).await?.as_ref() == Some(&from)
        {
            course.changing("branch").options(&["--delete", "--force"]).value(name).done().await?;
        }
        Err(failure)
    }

    /// How many files of a worktree have changes, new ones too.
    ///
    /// # Errors
    /// `NotTrusted` if its settings would start something the user has not agreed to: it has to be opened by itself first.
    pub async fn uncommitted_in(&self, folder: &Path) -> Result<usize, Failure> {
        if !folder.is_dir() {
            return Ok(0);
        }
        Ok(self.worktree_at(folder).await?.status(usize::MAX).await?.status.changes.len())
    }

    /// Removes a worktree. Its folder goes to the trash; its branch stays.
    ///
    /// # Errors
    /// `ChangedMeanwhile` if there is none in this folder, it has more changes than the user was told, or it is the first one or the one this [`Repository`] works in.
    pub async fn remove_worktree(&self, folder: &Path, told: Leaving, gone: Gone<'_>, control: &Control) -> Result<Removed, Failure> {
        let course = Course::begin(self, control).await?;
        let changed = || Failure::new(FailureKind::ChangedMeanwhile);
        let worktree = course.worktree(folder).await?;
        if worktree.main || self.layout().root.as_ref().is_some_and(|root| bytes::real(root) == bytes::real(folder)) {
            return Err(Failure::with_details(FailureKind::ChangedMeanwhile, "This folder can't be removed from itself."));
        }
        if let WorktreeState::Locked(why) = worktree.state {
            return Ok(Removed::Locked(why));
        }
        let mut record = Record::new(&course, Takes::RemoveWorktree);
        record.kept.extend(worktree.head.as_ref().and_then(|head| head.commit().cloned()));
        if folder.is_dir() {
            let there = self.worktree_at(folder).await?;
            let there = course.over(&there);
            let status = there.status().await?;
            if status.changes.len() > told.uncommitted {
                return Err(changed());
            }
            record.kept.extend(status.operation.and_then(|operation| operation.before));
            // Files in conflict have no tree; as they are on the disk they go to the trash.
            if status.changes.iter().all(|change| change.conflict.is_none()) {
                record.kept.push(there.staged_tree().await?);
            }
        }
        course.go_on()?;
        record.finished = true;
        let kept = course.keep(record).await?;
        if folder.is_dir() {
            match throw(folder.to_path_buf(), gone).await {
                Ok(true) => {}
                Ok(false) => {
                    course.forget(&kept).await?;
                    return Ok(Removed::NoTrash);
                }
                Err(failure) => return Err(failure),
            }
        }
        // The folder is gone, so this only takes away what git noted about it.
        course.changing("worktree").options(&["remove", "--force"]).value(&Folder(&worktree.folder)).done().await?;
        Ok(Removed::Done(kept.number))
    }

    /// Moves a worktree to another folder.
    ///
    /// # Errors
    /// `Exists` if something is there; `Unknown` with git's words if it is locked or has submodules.
    pub async fn move_worktree(&self, from: &Path, to: &Path, control: &Control) -> Result<(), Failure> {
        let course = Course::begin(self, control).await?;
        let worktree = course.worktree(from).await?;
        // Git would move it into a folder that is there.
        if to.symlink_metadata().is_ok() {
            return Err(Failure::new(FailureKind::Exists(to.display().to_string())));
        }
        course.changing("worktree").option("move").value(&Folder(&worktree.folder)).value(&Folder(to)).done().await?;
        Ok(())
    }

    /// Locks a worktree, so that nothing takes its entry away while its disk is not plugged in; or unlocks it.
    ///
    /// # Errors
    /// `ChangedMeanwhile` if there is none in this folder.
    pub async fn lock_worktree(&self, folder: &Path, locked: Option<&str>, control: &Control) -> Result<(), Failure> {
        let course = Course::begin(self, control).await?;
        let worktree = course.worktree(folder).await?;
        let is_locked = matches!(worktree.state, WorktreeState::Locked(_));
        let command = course.changing("worktree");
        let command = match locked {
            Some(_) if is_locked => return Ok(()),
            Some(reason) => command.option("lock").glued("--reason=", &Words(reason)),
            None if is_locked => command.option("unlock"),
            None => return Ok(()),
        };
        command.value(&Folder(&worktree.folder)).done().await?;
        Ok(())
    }

    /// Takes away the entries of worktrees whose folders are gone. The commits they stood at are kept.
    ///
    /// # Errors
    /// If git fails.
    pub async fn prune_worktrees(&self, control: &Control) -> Result<Option<u64>, Failure> {
        let course = Course::begin(self, control).await?;
        let missing = self.worktrees().await?.into_iter().filter(|worktree| worktree.state == WorktreeState::Missing);
        let mut record = Record::new(&course, Takes::RemoveWorktree);
        record.kept = missing.filter_map(|worktree| worktree.head?.commit().cloned()).collect();
        record.finished = true;
        let kept = if record.kept.is_empty() { None } else { Some(course.keep(record).await?.number) };
        course.changing("worktree").options(&["prune", "--expire=now"]).done().await?;
        Ok(kept)
    }
}

impl Course<'_> {
    async fn worktree(&self, folder: &Path) -> Result<asya_for_git_model::Worktree, Failure> {
        let real: PathBuf = bytes::real(folder);
        let found = self.repository.worktrees().await?.into_iter().find(|worktree| bytes::real(&worktree.folder) == real);
        found.ok_or_else(|| Failure::new(FailureKind::ChangedMeanwhile))
    }
}
