//! Changes put aside.
//!
//! *Can lose*: nothing. A stash that goes, because it was brought back, replaced or dropped, stays behind an [`Undo`](super::Undo).
//! *Cut off*: git makes the stash first and cleans the working tree after it, and it drops a stash only after it was brought back whole.

use asya_for_git_model::{BranchName, Failure, FailureKind, ObjectId, RepoPath, StashOrigin};

use super::{Control, Course, Takes, keep::Record, nothing_waits, portions};
use crate::{
    Repository, STASH_MARK, bytes,
    read::parse_paths,
    run::{Argument, Raw, Words},
};

/// `stash@{2}`: a place in the list, which moves when another one comes or goes.
struct At(usize);

impl Argument for At {
    fn argument(&self) -> Result<std::ffi::OsString, asya_for_git_model::NotOnThisSystem> {
        Ok(format!("stash@{{{}}}", self.0).into())
    }
}

impl Repository {
    /// Puts all changes aside, new files too, for the branch that is checked out. Changes inside of submodules stay. Gives the commit of the stash.
    ///
    /// # Errors
    /// `NothingToCommit` if there is nothing to put aside or no commit yet, `Exists` with the name of the branch if it has one already and `replace` is not
    /// set, `Conflicts` while a merge or the like waits.
    pub async fn stash(&self, replace: bool, control: &Control) -> Result<ObjectId, Failure> {
        Course::begin(self, control).await?.stash(replace).await
    }

    /// Brings a stash back. One of ours goes then; one that was made elsewhere stays.
    ///
    /// # Errors
    /// `WouldOverwrite` if files have changes, or new files stand where the stash has some; `Conflicts` if it came back but has to be solved: the stash is kept
    /// then. `ChangedMeanwhile` if there is no such stash any more.
    pub async fn unstash(&self, stash: &ObjectId, control: &Control) -> Result<Option<u64>, Failure> {
        let course = Course::begin(self, control).await?;
        nothing_waits(&course.status().await?)?;
        let origin = self.stashes().await?.into_iter().find(|found| found.commit == *stash).map(|found| found.origin);
        let origin = origin.ok_or_else(|| Failure::new(FailureKind::ChangedMeanwhile))?;
        course.go_on()?;
        course.unstash(stash).await?;
        if origin == StashOrigin::Elsewhere { Ok(None) } else { course.drop_stash(stash).await.map(Some) }
    }

    /// Drops a stash, on the user's word also one that was made elsewhere.
    ///
    /// # Errors
    /// `ChangedMeanwhile` if there is no such stash any more.
    pub async fn drop_stash(&self, stash: &ObjectId, control: &Control) -> Result<u64, Failure> {
        Course::begin(self, control).await?.drop_stash(stash).await
    }
}

impl Course<'_> {
    pub(super) async fn stash(&self, replace: bool) -> Result<ObjectId, Failure> {
        let status = self.status().await?;
        nothing_waits(&status)?;
        if status.head.commit().is_none() || status.changes.is_empty() {
            return Err(Failure::new(FailureKind::NothingToCommit));
        }
        let old = self.stash_of(status.head.branch()).await?;
        if let (Some(_), false, Some(branch)) = (&old, replace, status.head.branch()) {
            return Err(Failure::new(FailureKind::Exists(branch.to_string())));
        }
        // Without a branch it carries no name of one, and so it is one of those that we never touch unasked.
        let message = message_for(status.head.branch());
        let stash = self.push_stash(&message, true).await?;
        if let Some(old) = old {
            self.drop_stash(&old).await?;
        }
        Ok(stash)
    }

    /// Makes one of everything that changed.
    pub(super) async fn push_stash(&self, message: &[u8], new_files: bool) -> Result<ObjectId, Failure> {
        let before = self.newest_stash().await?;
        // It is not stopped in the middle: the stash would be there and the files as well, or only a part of them.
        let command = self.changing("stash").option("push");
        let command = if new_files { command.option("--include-untracked") } else { command }.option("--message");
        let ended = command.value(&Raw(message)).done().await;
        let after = self.newest_stash().await?.filter(|after| before.as_ref() != Some(after));
        match (ended, after) {
            (Ok(_), Some(stash)) => Ok(stash),
            // "No local changes to save": only something in a submodule changed.
            (Ok(_), None) => Err(Failure::new(FailureKind::NothingToCommit)),
            (Err(failure), _) => Err(failure),
        }
    }

    /// Brings one back and leaves it in the list. This is also a way back after the user stopped something, so it is not stopped itself. What was staged is staged again; if that does not fit any more, only the files come back.
    pub(super) async fn unstash(&self, stash: &ObjectId) -> Result<(), Failure> {
        // Git would bring the changed files back first and then stop at a new one that is in the way.
        let parents = self.repository.parents(stash).await?;
        if let Some(new) = parents.get(2) {
            let files = self.in_the_way(None, new).await?;
            if !files.is_empty() {
                return Err(Failure::new(FailureKind::WouldOverwrite(files)));
            }
        }
        let apply = |index: bool| {
            let command = self.changing("stash").option("apply");
            if index { command.option("--index") } else { command }.value(stash)
        };
        let Err(failure) = apply(true).done().await else { return Ok(()) };
        if failure.details.contains("Try without --index") {
            return apply(false).done().await.map(|_| ());
        }
        Err(failure)
    }

    pub(super) async fn drop_stash(&self, stash: &ObjectId) -> Result<u64, Failure> {
        let (place, message) = self.place_of(stash).await?.ok_or_else(|| Failure::new(FailureKind::ChangedMeanwhile))?;
        let mut record = Record::new(self, Takes::DropStash);
        record.stash = Some((stash.clone(), message));
        let kept = self.keep(record).await?;
        if let Err(failure) = self.take_out(stash, place).await {
            self.forget(&kept).await?;
            return Err(failure);
        }
        self.finish(kept).await
    }

    /// Takes a stash out of the list. Somebody else has to hold it.
    pub(super) async fn take_out(&self, stash: &ObjectId, place: usize) -> Result<(), Failure> {
        // The places move when somebody makes another one, so it is looked at once more.
        let still = self.place_of(stash).await?.is_some_and(|(now, _)| now == place);
        if !still {
            return Err(Failure::new(FailureKind::ChangedMeanwhile));
        }
        self.tidy("stash").options(&["drop", "--quiet"]).value(&At(place)).done().await?;
        Ok(())
    }

    /// Undoes a stash that was only made on the way: all of it is back in the files after that.
    pub(super) async fn stash_back(&self, stash: &ObjectId) -> Result<(), Failure> {
        self.unstash(stash).await?;
        match self.place_of(stash).await? {
            Some((place, _)) => self.take_out(stash, place).await,
            None => Ok(()),
        }
    }

    /// The stash of this app for a branch.
    pub(super) async fn stash_of(&self, branch: Option<&BranchName>) -> Result<Option<ObjectId>, Failure> {
        let Some(branch) = branch else { return Ok(None) };
        let ours = StashOrigin::Ours(branch.clone());
        Ok(self.repository.stashes().await?.into_iter().find(|stash| stash.origin == ours).map(|stash| stash.commit))
    }

    async fn newest_stash(&self) -> Result<Option<ObjectId>, Failure> {
        let command = self.repository.command("rev-parse").options(&["--verify", "--quiet"]).value(&Words("refs/stash"));
        Ok(bytes::id(bytes::one_answer(&command.done_with(&[0, 1]).await?.stdout)))
    }

    /// Where it stands in the list, and its message.
    pub(super) async fn place_of(&self, stash: &ObjectId) -> Result<Option<(usize, Vec<u8>)>, Failure> {
        let format = "--format=%H%x00%gs";
        let answer = self.repository.command("stash").options(&["list", "-z", "--no-show-signature", format]).done().await?;
        let records = bytes::records(&answer.stdout, 2)?;
        let place = records.iter().position(|record| bytes::id(record[0]).as_ref() == Some(stash));
        Ok(place.map(|place| (place, records[place][1].to_vec())))
    }

    /// After a branch got another name, its stash is still its own.
    pub(super) async fn rename_stash(&self, from: &BranchName, to: &BranchName) -> Result<(), Failure> {
        let Some(stash) = self.stash_of(Some(from)).await? else { return Ok(()) };
        let message = [&b"On "[..], to.as_bytes(), b": ", &message_for(Some(to))[..]].concat();
        let Some((place, old)) = self.place_of(&stash).await? else { return Ok(()) };
        // Git does not store the newest one a second time, so it goes first and is held by a ref of ours meanwhile.
        let mut record = Record::new(self, Takes::DropStash);
        record.stash = Some((stash.clone(), old));
        let kept = self.keep(record).await?;
        self.take_out(&stash, place).await?;
        self.tidy("stash").options(&["store", "--message"]).value(&Raw(&message)).value(&stash).done().await?;
        self.forget(&kept).await?;
        Ok(())
    }
}

impl Repository {
    /// The files of a stash, also of one that was made elsewhere.
    ///
    /// # Errors
    /// If there is no such stash or git fails.
    pub async fn stash_files(&self, stash: &ObjectId) -> Result<Vec<RepoPath>, Failure> {
        let new_files = self.parents(stash).await?.len() == 3;
        self.stashed_files(stash, new_files).await
    }

    /// The files of a stash that have changes here now or stand where it has new ones: it can't come back over them.
    ///
    /// # Errors
    /// If git fails.
    pub async fn stash_in_the_way(&self, stash: &ObjectId) -> Result<Vec<RepoPath>, Failure> {
        let files = self.stash_files(stash).await?;
        let mut busy = Vec::new();
        for names in portions(&files) {
            let command =
                self.command("status").options(&["--porcelain", "-z", "--no-renames", "--untracked-files=all", "--ignored=matching"]);
            let answer = names.iter().fold(command, crate::run::Command::path).done().await?;
            let lines = answer.stdout.split(|&byte| byte == 0).filter_map(|line| line.get(3..)).map(<[u8]>::to_vec);
            busy.extend(parse_paths(&lines.flat_map(|line| [line, vec![0]].concat()).collect::<Vec<_>>())?);
        }
        Ok(busy)
    }
}

fn message_for(branch: Option<&BranchName>) -> Vec<u8> {
    let name = branch.map_or(&b"(no branch)"[..], BranchName::as_bytes);
    [STASH_MARK.as_bytes(), name].concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stash_without_a_branch_is_nobodys() {
        assert_eq!(message_for(Some(&BranchName::new("main").unwrap())), b"asya-for-git: main");
        // A space and brackets: no branch can have this name.
        assert!(BranchName::new(message_for(None).strip_prefix(STASH_MARK.as_bytes()).unwrap()).is_err());
        assert_eq!(At(2).argument().unwrap(), "stash@{2}");
    }
}
