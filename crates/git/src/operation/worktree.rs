//! Worktrees: further folders of one repository, each with a branch of its own.
//!
//! *Can lose*: when one is removed, its files, which go to the trash whole, and the commit it stood at and what was staged, which are behind an
//! [`Undo`](super::Undo). Git keeps the repositories of its submodules with its entry and takes them away with it, so the user has to be told of those.
//! *Cut off*: git takes away what it began. A folder in the trash whose entry is still there is shown as missing, and [`Repository::prune_worktrees`] tidies.

use std::{
    fs, io,
    path::{Component, Path, PathBuf},
};

use asya_for_git_model::{BranchName, Failure, FailureKind, ObjectId, Revision, WorktreeState};

use super::{
    Control, Course, Gone, KeptFrom, Takes,
    clone::free,
    discard::{repositories_in, throw},
    keep::{Record, Stand},
};
use crate::{
    Repository, bytes,
    failure::of_system,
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

/// What goes with a worktree: what [`Repository::leaving`] found, and what the user was told before it is removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Leaving {
    /// How many files in it have changes, new ones too.
    pub uncommitted: usize,
    /// How many files and whole folders in it are ignored, such as `.env` or what was built.
    pub ignored: usize,
    /// It has repositories of submodules. Commits in them that were never pushed are nowhere else.
    pub submodules: bool,
}

/// How removing one ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Removed {
    /// It is gone. The number holds what was checked out and staged.
    Done(u64),
    /// There is no trash for this folder. Nothing was changed; the user has to be asked before [`Gone::ForGood`].
    NoTrash,
    /// There is no trash, and these folders in it are repositories of their own, whose commits may be nowhere else. Nothing was changed, also with [`Gone::ForGood`]:
    /// the user has to take them away first.
    Repositories(Vec<PathBuf>),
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
        if self.layout().partial {
            let wanted = match checkout {
                Checkout::Branch(name) => Revision::Ref(name.to_ref()),
                Checkout::New { from, .. } => from.clone(),
                Checkout::Commit(id) => Revision::Object(id.clone()),
            };
            course.bring_files(None, &course.commit_of(&wanted).await?).await?;
        }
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

    /// What would go with a worktree.
    ///
    /// # Errors
    /// `NotTrusted` if its settings would start something the user has not agreed to: it has to be opened by itself first.
    pub async fn leaving(&self, folder: &Path) -> Result<Leaving, Failure> {
        let submodules = self.submodules_of(folder)?.is_some();
        if !folder.is_dir() {
            return Ok(Leaving { submodules, ..Leaving::default() });
        }
        let there = self.worktree_at(folder).await?;
        let uncommitted = there.status(usize::MAX).await?.status.changes.len();
        Ok(Leaving { uncommitted, ignored: there.ignored().await?, submodules })
    }

    /// Whole folders count as one: nobody counts what a build has left.
    async fn ignored(&self) -> Result<usize, Failure> {
        let options = ["--others", "--ignored", "--exclude-standard", "--directory", "-z"];
        let answer = self.command("ls-files").options(&options).done().await?;
        Ok(answer.stdout.split(|&byte| byte == 0).filter(|name| !name.is_empty()).count())
    }

    /// Where git keeps the repositories of the submodules of a worktree. The folder of the worktree itself may be gone, so its entry is looked for by what
    /// stands in it (gitrepository-layout(5), `worktrees/<id>/gitdir`).
    fn submodules_of(&self, folder: &Path) -> Result<Option<PathBuf>, Failure> {
        let entries = self.layout().common_dir.join("worktrees");
        let found = match entries.read_dir() {
            Ok(found) => found,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(of_system(&entries, &error)),
        };
        for entry in found {
            let entry = entry.map_err(|error| of_system(&entries, &error))?.path();
            // One without it is damaged, and belongs to no folder.
            let Ok(place) = fs::read(entry.join("gitdir")) else { continue };
            // Since 2.48 it can be a path from the entry on (`worktree.useRelativePaths`).
            let Some(place) = bytes::path(place.trim_ascii_end()).map(|place| without_steps_back(&entry.join(place))) else { continue };
            if place.parent().is_some_and(|place| bytes::real(place) == bytes::real(folder)) {
                let modules = entry.join("modules");
                let has_some = modules.read_dir().is_ok_and(|mut modules| modules.next().is_some());
                return Ok(has_some.then_some(modules));
            }
        }
        Ok(None)
    }

    /// The repositories in a worktree of which the user was not told: all but the worktree itself and those of its submodules that Git keeps in `modules`.
    async fn own_repositories(&self, folder: &Path, modules: Option<&Path>) -> Result<Vec<PathBuf>, Failure> {
        let modules = modules.map(bytes::real);
        let is_told = |place: &Path| {
            let Some(leads_to) =
                fs::read(place.join(".git")).ok().and_then(|said| bytes::path(said.strip_prefix(b"gitdir: ")?.trim_ascii_end()))
            else {
                return false;
            };
            modules.as_ref().is_some_and(|modules| bytes::real(&without_steps_back(&place.join(leads_to))).starts_with(modules))
        };
        Ok(repositories_in(folder).await?.into_iter().filter(|place| place != folder && !is_told(place)).collect())
    }

    /// Removes a worktree. Its folder goes to the trash; its branch stays. The repositories of its submodules go only if the user was told of them, to the
    /// trash too if that takes them.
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
        let submodules = self.submodules_of(&worktree.folder)?;
        if submodules.is_some() && !told.submodules {
            return Err(Failure::with_details(FailureKind::ChangedMeanwhile, "It has submodules with repositories of their own."));
        }
        let mut record = Record::new(&course, Takes::RemoveWorktree);
        record.kept.extend(worktree.head.as_ref().and_then(|head| head.commit().cloned()));
        if folder.is_dir() {
            let there = self.worktree_at(folder).await?;
            let there = course.over(&there);
            let status = there.status().await?;
            if status.changes.len() > told.uncommitted || there.repository.ignored().await? > told.ignored {
                return Err(changed());
            }
            record.kept.extend(status.operation.and_then(|operation| operation.before));
            // Files in conflict have no tree; as they are on the disk they go to the trash.
            if status.changes.iter().all(|change| change.conflict.is_none()) {
                let beside = status.head.commit().cloned().into_iter().collect();
                record.files.push(Stand { of: KeptFrom::Worktree, id: there.staged_tree().await?, beside });
            }
        }
        if matches!(gone, Gone::ForGood) {
            let own = self.own_repositories(&worktree.folder, submodules.as_deref()).await?;
            if !own.is_empty() {
                return Ok(Removed::Repositories(own));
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
                    let own = self.own_repositories(&worktree.folder, submodules.as_deref()).await?;
                    return Ok(if own.is_empty() { Removed::NoTrash } else { Removed::Repositories(own) });
                }
                Err(failure) => return Err(failure),
            }
        }
        if let Some(submodules) = submodules {
            // The user has given them up, so this is only kinder. If they stay, git takes them away.
            let _ = throw(submodules, gone).await;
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

    /// Takes away the entries of worktrees whose folders are gone. The commits they stood at are kept. An entry that still has the repositories of submodules stays:
    /// [`remove_worktree`](Self::remove_worktree) takes it away when the user was told.
    ///
    /// # Errors
    /// If git fails.
    pub async fn prune_worktrees(&self, control: &Control) -> Result<Option<u64>, Failure> {
        let course = Course::begin(self, control).await?;
        let (mut missing, mut some_stay) = (Vec::new(), false);
        for worktree in self.worktrees().await?.into_iter().filter(|worktree| !worktree.main && worktree.state == WorktreeState::Missing) {
            if self.submodules_of(&worktree.folder)?.is_none() {
                missing.push(worktree);
            } else {
                some_stay = true;
            }
        }
        let mut record = Record::new(&course, Takes::RemoveWorktree);
        record.kept = missing.iter().filter_map(|worktree| worktree.head.as_ref()?.commit().cloned()).collect();
        record.finished = true;
        let kept = if record.kept.is_empty() { None } else { Some(course.keep(record).await?.number) };
        if !some_stay {
            course.changing("worktree").options(&["prune", "--expire=now"]).done().await?;
            return Ok(kept);
        }
        // `prune` would take all of them.
        for worktree in missing {
            course.changing("worktree").options(&["remove", "--force"]).value(&Folder(&worktree.folder)).done().await?;
        }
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

/// The same path without `..`. What is not there any more can't be asked of the system.
fn without_steps_back(path: &Path) -> PathBuf {
    let mut plain = PathBuf::new();
    for part in path.components() {
        if part == Component::ParentDir {
            plain.pop();
        } else {
            plain.push(part);
        }
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_back_are_taken() {
        assert_eq!(without_steps_back(Path::new("/a/.git/worktrees/b/../../../../c/.git")), Path::new("/c/.git"));
        assert_eq!(without_steps_back(Path::new("/a/b")), Path::new("/a/b"));
    }
}
