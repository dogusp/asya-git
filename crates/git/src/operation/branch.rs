//! Branches.
//!
//! *Can lose*: the commits of a deleted branch that are nowhere else, which are behind an [`Undo`](super::Undo). Changes in files are never lost: git
//! refuses to switch over them.
//! *Cut off*: a switch that was stopped, or that could not write a file, goes back to where it was. If the changes were stashed for it, they come back.

use asya_for_git_model::{
    BranchName, Failure, FailureKind, Head, ObjectId, RefName, RemoteAddress, RemoteName, RepoPath, Revision, Upstream,
};

use super::{Control, Course, Takes, branch_of, busy, keep::Record, nothing_waits, remote::is_refusal};
use crate::{
    Repository, bytes,
    read::config::{self, Entry},
    run::{Output, Raw, Words},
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
    /// The stash that was to be replaced is still there beside the new one, for this reason.
    pub not_replaced: Option<Failure>,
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
        Course::begin(self, control).await?.switch_whole(to, carry).await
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

    /// Deletes a branch at a remote. Taking that back makes a branch here at the same commit; if there is one of this name here, the commit is only kept.
    ///
    /// # Errors
    /// `LeaseLost` if it is not where the user saw it. If the connection broke, it may be gone all the same: its commit stays kept then.
    pub async fn delete_remote_branch(
        &self,
        remote: &RemoteName,
        name: &BranchName,
        seen: &ObjectId,
        control: &Control,
    ) -> Result<u64, Failure> {
        let course = Course::begin(self, control).await?;
        let mut record = Record::new(&course, Takes::DeleteBranch);
        if course.at(Some(&name.to_ref())).await?.is_none() {
            record = record.moving(Some(name.to_ref()), Some(seen.clone()), None);
        } else {
            record.kept.push(seen.clone());
        }
        record.finished = true;
        let mut kept = course.keep(record).await?;
        if let Err(failure) = course.delete_at_remote(remote, &name.to_ref(), seen).await {
            if is_refusal(&failure) {
                course.forget(&kept).await?;
            } else {
                course.close(&mut kept).await?;
            }
            return Err(failure);
        }
        Ok(kept.number)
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

    /// Switches, and drops the stash that the new one replaces when everything else is done.
    async fn switch_whole(&self, to: &Switch, carry: Carry) -> Result<Switched, Failure> {
        let (mut switched, old) = self.switch(to, carry).await?;
        switched.not_replaced = self.drop_replaced(old).await;
        Ok(switched)
    }

    /// Why a stash that was replaced could not be dropped. It is no reason to undo what was done.
    pub(super) async fn drop_replaced(&self, old: Option<ObjectId>) -> Option<Failure> {
        self.drop_stash(&old?).await.err()
    }

    /// Gives also the stash that is to be dropped in the end.
    pub(super) async fn switch(&self, to: &Switch, carry: Carry) -> Result<(Switched, Option<ObjectId>), Failure> {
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
        self.bring_files(from.as_ref(), &target).await?;
        let mut in_the_way = self.in_the_way(from.as_ref(), &target).await?;
        if matches!(carry, Carry::Stash { .. }) {
            // New files go into the stash; ignored ones stay where they are.
            in_the_way = self.without_those_along(in_the_way, &status, true);
        }
        if !in_the_way.is_empty() {
            return Err(Failure::new(FailureKind::WouldOverwrite(in_the_way)));
        }
        let (stash, old) = match carry {
            Carry::Stash { replace } if !status.changes.is_empty() => match self.put_aside(&status, replace).await {
                Ok((stash, old)) => (Some(stash), old),
                // Only submodules have changes, and those come along anyway.
                Err(failure) if failure.kind == FailureKind::NothingToCommit => (None, None),
                Err(failure) => return Err(failure),
            },
            _ => (None, None),
        };
        // After a stash the index is that of the commit.
        let staged = match (&stash, &from) {
            (Some(_), Some(from)) => from.clone(),
            _ => self.staged_tree().await?,
        };
        let command = self.command("switch").options(&["--no-guess", "--progress"]);
        let command = match name {
            Some(name) => command.value(name),
            None => command.option("--detach").value(&target),
        };
        let ended = self.hooked(command).await;
        let head = self.status().await?.head;
        let busy: &[RepoPath] = if stash.is_some() { &[] } else { &busy };
        // `post-checkout` can fail, and git with it, but by then the branch is checked out.
        let failure = if head.branch() == name && head.commit() == Some(&target) {
            let Some(failure) = self.half_written(ended.as_ref().ok(), from.as_ref(), &target, busy).await? else {
                return Ok((Switched { head, stash, not_replaced: None }, old));
            };
            self.step_back(&status.head, &target, &staged, busy).await?;
            failure
        } else {
            if head.commit() == from.as_ref() {
                self.put_back(from.as_ref(), &target, busy).await?;
            }
            ended.err().unwrap_or_else(|| Failure::new(FailureKind::ChangedMeanwhile))
        };
        if let Some(stash) = stash {
            self.stash_back(&stash).await?;
        }
        Err(failure)
    }

    /// Git moves on to the other branch and calls that a success also if it could not write a file, as on a full disk: only its words tell.
    async fn half_written(
        &self,
        output: Option<&Output>,
        from: Option<&ObjectId>,
        target: &ObjectId,
        busy: &[RepoPath],
    ) -> Result<Option<Failure>, Failure> {
        let (Some(output), Some(from)) = (output, from) else { return Ok(None) };
        let said = before_it_moved(&output.stderr);
        if !said.split(|&byte| byte == b'\n').any(|line| line.starts_with(b"error: ")) {
            return Ok(None);
        }
        // A filter can say something of this kind too, so the files decide.
        let differ = self.differ_from(target).await?;
        let changed = self.repository.changed(&[Revision::Object(from.clone()), Revision::Object(target.clone())], None).await?;
        let wrong = changed.iter().any(|file| differ.binary_search(&file.path).is_ok() && busy.binary_search(&file.path).is_err());
        Ok(wrong.then(|| self.repository.refused(said)))
    }

    /// The way back from such a half switch: to `head`, with what was staged then.
    async fn step_back(&self, head: &Head, target: &ObjectId, staged: &ObjectId, busy: &[RepoPath]) -> Result<(), Failure> {
        self.put_back(head.commit(), target, busy).await?;
        let command = match head {
            Head::Branch(name, _) | Head::Unborn(name) => self.tidy("symbolic-ref").value(&Words("HEAD")).value(&name.to_ref()),
            Head::Detached(id) => self.tidy("update-ref").option("--no-deref").value(&Words("HEAD")).value(id),
        };
        command.done().await?;
        self.unlocked(|| self.tidy("read-tree").option("--reset").value(&Revision::Object(staged.clone()))).await?;
        self.refresh().await;
        Ok(())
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
        let mut kept = self.keep(record).await?;
        let at_remote = match &delete.at_remote {
            Some((remote, branch, seen)) => self.delete_at_remote(remote, &branch.to_ref(), seen).await,
            None => Ok(()),
        };
        // The one here is still there when something fails. The one at the remote may not be, and only the record has its commit then.
        let untouched = at_remote.as_ref().err().map_or(delete.at_remote.is_none(), is_refusal);
        let ended = match at_remote {
            Ok(()) => self.changing("branch").options(&["--delete", "--force"]).value(&delete.name).done().await.map(|_| ()),
            failed => failed,
        };
        let Err(failure) = ended else { return self.finish(kept).await };
        if untouched {
            self.forget(&kept).await?;
        } else {
            self.close(&mut kept).await?;
        }
        Err(failure)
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
        self.switch_whole(&Switch::Branch(request.name.clone()), carry).await
    }

    /// The branch that is checked out and what it follows.
    pub(super) async fn followed(&self) -> Result<(RefName, Upstream), Failure> {
        let status = self.status().await?;
        branch_of(&status.head).zip(status.upstream).ok_or_else(|| Failure::new(FailureKind::NotFound))
    }
}

/// What git said before it was on the other branch. `post-checkout` runs after these words, and what it says is not git's.
fn before_it_moved(stderr: &[u8]) -> &[u8] {
    let moved = |line: &&[u8]| line.starts_with(b"Switched to ") || line.starts_with(b"HEAD is now at ");
    let length = stderr.split_inclusive(|&byte| byte == b'\n').take_while(|line| !moved(line)).map(<[u8]>::len).sum();
    &stderr[..length]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_hook_says_is_not_taken_for_git() {
        let git = "error: unable to write file x\n";
        for moved in ["Switched to branch 'side'\n", "HEAD is now at 7c41e9a One\n"] {
            assert_eq!(before_it_moved(format!("{git}{moved}error: mine\n").as_bytes()), git.as_bytes());
            assert_eq!(before_it_moved(format!("{moved}error: mine\n").as_bytes()), b"");
        }
        assert_eq!(before_it_moved(git.as_bytes()), git.as_bytes());
    }
}
