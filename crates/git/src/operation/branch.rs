//! Branches.
//!
//! *Can lose*: the commits of a deleted branch that are nowhere else, which are behind an [`Undo`](super::Undo). Changes in files are never lost: git
//! refuses to switch over them.
//! *Cut off*: a switch that was stopped goes back to where it was. If the changes were stashed for it, they come back.

use asya_for_git_model::{BranchName, Failure, FailureKind, Head, ObjectId, RefName, RemoteAddress, RemoteName, Revision, Upstream};

use super::{Control, Course, Takes, branch_of, busy, keep::Record, nothing_waits};
use crate::{
    Repository, bytes,
    read::config::{self, Entry},
    run::{Raw, Words},
};

/// What happens to the changes in the files when another branch is checked out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Carry {
    /// They come along. Where they don't fit, git refuses and nothing is done.
    Bring,
    /// They stay with the branch they were made on, in its stash.
    Stash {
        /// The one that branch has already may be replaced.
        replace: bool,
    },
}

/// What is to be checked out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Switch {
    /// A branch.
    Branch(BranchName),
    /// A commit, without a branch.
    Commit(ObjectId),
}

/// Another branch is checked out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Switched {
    /// What is checked out now.
    pub head: Head,
    /// The stash the changes went into.
    pub stash: Option<ObjectId>,
}

/// A branch that is to be deleted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Delete {
    /// Its name.
    pub name: BranchName,
    /// Also if it has commits that are nowhere else: the user was asked.
    pub not_merged: bool,
    /// Also this branch at a remote, if it still stands at the commit the user saw.
    pub at_remote: Option<(RemoteName, BranchName, ObjectId)>,
}

impl Repository {
    /// Makes a branch at `from`, or where `HEAD` is. If it `follow`s, `from` has to be a branch at a remote. Before the first commit there is only the
    /// name of the branch to come, and that one is changed.
    ///
    /// # Errors
    /// `Exists` if there is one of this name.
    pub async fn create_branch(&self, name: &BranchName, from: Option<&Revision>, follow: bool, control: &Control) -> Result<(), Failure> {
        Course::begin(self, control).await?.create_branch(name, from, follow).await
    }

    /// Checks something else out.
    ///
    /// # Errors
    /// `WouldOverwrite` if changes, new files or ignored ones stand in the way, `BranchElsewhere` if another worktree has it, `Exists` if the changes were to go
    /// into a stash and there is one, `Conflicts` while a merge or the like waits. Nothing was changed then.
    pub async fn switch(&self, to: &Switch, carry: Carry, control: &Control) -> Result<Switched, Failure> {
        Course::begin(self, control).await?.switch(to, carry).await
    }

    /// Gives a branch another name. Its stash stays its own. The branch at the remote keeps its name.
    ///
    /// # Errors
    /// `Exists` if there is one of the new name.
    pub async fn rename_branch(&self, from: &BranchName, to: &BranchName, control: &Control) -> Result<(), Failure> {
        let course = Course::begin(self, control).await?;
        course.tidy("branch").option("--move").value(from).value(to).done().await?;
        course.rename_stash(from, to).await
    }

    /// Deletes a branch, and the one at the remote before it if that is wanted.
    ///
    /// # Errors
    /// `NotMerged` if it has commits that are nowhere else, `BranchElsewhere` if it is checked out, also here; `LeaseLost` if the one at the remote moved.
    pub async fn delete_branch(&self, delete: &Delete, control: &Control) -> Result<u64, Failure> {
        Course::begin(self, control).await?.delete_branch(delete).await
    }

    /// Deletes a branch at a remote. Taking that back makes a branch here at the same commit.
    ///
    /// # Errors
    /// `LeaseLost` if it is not where the user saw it.
    pub async fn delete_remote_branch(
        &self,
        remote: &RemoteName,
        name: &BranchName,
        seen: &ObjectId,
        control: &Control,
    ) -> Result<Option<u64>, Failure> {
        let course = Course::begin(self, control).await?;
        course.delete_at_remote(remote, &name.to_ref(), seen).await?;
        if course.at(Some(&name.to_ref())).await?.is_some() {
            return Ok(None);
        }
        let mut record = Record::new(&course, Takes::DeleteBranch).moving(Some(name.to_ref()), Some(seen.clone()), None);
        record.finished = true;
        Ok(Some(course.keep(record).await?.number))
    }

    /// Says which branch at a remote this one follows, or none.
    ///
    /// # Errors
    /// `NotFound` if there is no such branch at the remote, as far as is known here.
    pub async fn follow(&self, name: &BranchName, upstream: Option<(&RemoteName, &BranchName)>, control: &Control) -> Result<(), Failure> {
        let course = Course::begin(self, control).await?;
        let command = course.tidy("branch");
        let command = if let Some((remote, branch)) = upstream {
            let there = branch.to_ref_at(remote);
            if course.at(Some(&there)).await?.is_none() {
                return Err(Failure::new(FailureKind::NotFound));
            }
            command.option("--set-upstream-to").value(&there)
        } else {
            let status = self.branches_named(&name.to_ref()).await?;
            if !status.iter().any(|branch| branch.reference == name.to_ref() && branch.upstream.is_some()) {
                return Ok(());
            }
            command.option("--unset-upstream")
        };
        command.value(name).done().await?;
        Ok(())
    }

    /// Checks out the branch of a pull request: fetches it and makes a branch here if there is none of this name.
    ///
    /// # Errors
    /// Those of fetching and of [`switch`](Self::switch).
    pub async fn check_out_pull_request(&self, request: &PullBranch, carry: Carry, control: &Control) -> Result<Switched, Failure> {
        Course::begin(self, control).await?.check_out_pull_request(request, carry).await
    }
}

/// The branch of a pull request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullBranch {
    /// The remote it is fetched from.
    pub remote: RemoteName,
    /// Its address, if this repository has no such remote yet: it is added.
    pub address: Option<RemoteAddress>,
    /// The branch there; or, if the repository it came from is gone, the ref under which the service keeps it, such as `refs/pull/5/head`.
    pub source: RefName,
    /// The branch here.
    pub name: BranchName,
}

impl Course<'_> {
    pub(super) async fn create_branch(&self, name: &BranchName, from: Option<&Revision>, follow: bool) -> Result<(), Failure> {
        let head = self.at(None).await?;
        if from.is_none() && head.is_none() && self.repository.is_unborn().await? {
            if self.at(Some(&name.to_ref())).await?.is_some() {
                return Err(Failure::new(FailureKind::Exists(name.to_string())));
            }
            self.tidy("symbolic-ref").value(&Words("HEAD")).value(&name.to_ref()).done().await?;
            return Ok(());
        }
        let command = self.tidy("branch").option(if follow { "--track" } else { "--no-track" });
        command.value(name).value(from.unwrap_or(&Revision::Head)).done().await?;
        Ok(())
    }

    pub(super) async fn switch(&self, to: &Switch, carry: Carry) -> Result<Switched, Failure> {
        let status = self.status().await?;
        nothing_waits(&status)?;
        let (target, name) = match to {
            Switch::Branch(name) => (Revision::Ref(name.to_ref()), Some(name)),
            Switch::Commit(id) => (Revision::Object(id.clone()), None),
        };
        let target = self.commit_of(&target).await?;
        if let Some(name) = name
            && let Some(folder) = self.checked_out_at(name).await?.filter(|folder| Some(folder) != self.repository.layout().root.as_ref())
        {
            return Err(Failure::new(FailureKind::BranchElsewhere(folder)));
        }
        let from = status.head.commit().cloned();
        let busy = busy(&status);
        let stash = match carry {
            Carry::Stash { replace } if !status.changes.is_empty() => match self.stash(replace).await {
                Ok(stash) => Some(stash),
                // Only submodules have changes, and those come along anyway.
                Err(failure) if failure.kind == FailureKind::NothingToCommit => None,
                Err(failure) => return Err(failure),
            },
            _ => None,
        };
        if let Err(failure) = self.nothing_in_the_way(from.as_ref(), &target).await {
            if let Some(stash) = stash {
                self.stash_back(&stash).await?;
            }
            return Err(failure);
        }
        let command = self.command("switch").options(&["--no-guess", "--progress"]);
        let command = match name {
            Some(name) => command.value(name),
            None => command.option("--detach").value(&target),
        };
        let ended = self.hooked(command).await;
        let head = self.status().await?.head;
        // `post-checkout` can fail, and git with it, but by then the branch is checked out.
        if head.branch() == name && head.commit() == Some(&target) {
            return Ok(Switched { head, stash });
        }
        let failure = ended.err().unwrap_or_else(|| Failure::new(FailureKind::ChangedMeanwhile));
        if head.commit() == from.as_ref() {
            let busy = if stash.is_some() { &[][..] } else { &busy };
            self.put_back(from.as_ref(), &target, busy).await?;
        }
        if let Some(stash) = stash {
            self.stash_back(&stash).await?;
        }
        Err(failure)
    }

    /// The folder of the worktree that has this branch out.
    async fn checked_out_at(&self, name: &BranchName) -> Result<Option<std::path::PathBuf>, Failure> {
        let branches = self.repository.branches_named(&name.to_ref()).await?;
        Ok(branches.into_iter().find(|branch| branch.reference == name.to_ref()).and_then(|branch| branch.elsewhere))
    }

    async fn delete_branch(&self, delete: &Delete) -> Result<u64, Failure> {
        let name = delete.name.to_ref();
        let tip = self.at(Some(&name)).await?.ok_or_else(|| Failure::new(FailureKind::NotFound))?;
        let here = self.repository.command("symbolic-ref").options(&["--quiet", "HEAD"]).run().await?;
        let here = (bytes::one_answer(&here.stdout) == name.as_bytes()).then(|| self.repository.layout().root.clone()).flatten();
        if let Some(folder) = here.or(self.checked_out_at(&delete.name).await?) {
            return Err(Failure::new(FailureKind::BranchElsewhere(folder)));
        }
        if !delete.not_merged && self.is_only_at(&tip, &name, delete.at_remote.as_ref()).await? {
            return Err(Failure::new(FailureKind::NotMerged(delete.name.clone())));
        }
        self.go_on()?;
        let mut record = Record::new(self, Takes::DeleteBranch).moving(Some(name), Some(tip), None);
        let prefix = format!("branch.{}.", String::from_utf8_lossy(delete.name.as_bytes()));
        record.settings = self
            .own_settings()
            .await?
            .into_iter()
            .filter(|entry| entry.key.starts_with(&prefix))
            .map(|entry| (entry.key, entry.value))
            .collect();
        record.kept.extend(delete.at_remote.iter().map(|(_, _, seen)| seen.clone()));
        let kept = self.keep(record).await?;
        let ended = async {
            if let Some((remote, branch, seen)) = &delete.at_remote {
                self.delete_at_remote(remote, &branch.to_ref(), seen).await?;
            }
            self.repository.command("branch").writes().options(&["--delete", "--force"]).value(&delete.name).done().await
        };
        if let Err(failure) = ended.await {
            self.forget(&kept).await?;
            return Err(failure);
        }
        self.finish(kept).await
    }

    /// Whether commits of a ref are reachable from nothing else. What only our own notes hold does not count, nor does what is deleted together with it.
    async fn is_only_at(
        &self,
        tip: &ObjectId,
        name: &RefName,
        at_remote: Option<&(RemoteName, BranchName, ObjectId)>,
    ) -> Result<bool, Failure> {
        let mut without = vec![name.clone()];
        without.extend(at_remote.map(|(remote, branch, _)| branch.to_ref_at(remote)));
        let command = self.repository.command("rev-list").option("--max-count=1").value(tip).value(&Words("--not"));
        let command = command.value(&Words("--exclude=refs/asya-for-git/*"));
        let command = without.iter().fold(command, |command, name| command.value(&Raw(&[&b"--exclude="[..], name.as_bytes()].concat())));
        Ok(!command.value(&Words("--all")).done().await?.stdout.is_empty())
    }

    /// What the repository's own configuration says.
    pub(super) async fn own_settings(&self) -> Result<Vec<Entry>, Failure> {
        let answer = self.repository.command("config").options(&["--local", "--list", "-z", "--show-scope"]).done().await?;
        Ok(config::parse_list(&answer.stdout)?)
    }

    async fn check_out_pull_request(&self, request: &PullBranch, carry: Carry) -> Result<Switched, Failure> {
        let known = self.repository.remotes().await?.into_iter().any(|remote| remote.name == request.remote);
        if let (Some(address), false) = (&request.address, known) {
            self.add_remote(&request.remote, address).await?;
        }
        let there = request.source.branch();
        let to = there.as_ref().map(|branch| branch.to_ref_at(&request.remote));
        self.fetch_one(&request.remote, &request.source, to.as_ref()).await?;
        if self.at(Some(&request.name.to_ref())).await?.is_none() {
            let from = match &to {
                Some(to) => Revision::Ref(to.clone()),
                None => {
                    let answer = self.repository.command("rev-parse").option("--verify").value(&Words("FETCH_HEAD")).done().await?;
                    Revision::Object(bytes::id(bytes::one_answer(&answer.stdout)).ok_or_else(|| Failure::new(FailureKind::NotFound))?)
                }
            };
            self.create_branch(&request.name, Some(&from), to.is_some()).await?;
        }
        self.switch(&Switch::Branch(request.name.clone()), carry).await
    }

    /// The branch that is checked out and what it follows.
    pub(super) async fn followed(&self) -> Result<(RefName, Upstream), Failure> {
        let status = self.status().await?;
        branch_of(&status.head).zip(status.upstream).ok_or_else(|| Failure::new(FailureKind::NotFound))
    }
}
