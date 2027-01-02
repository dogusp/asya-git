//! Changes put aside.
//!
//! *Can lose*: nothing. A stash that goes, because it was brought back, replaced or dropped, stays behind an [`Undo`](super::Undo). What a stash does not
//! keep, as ignored files in a folder that took the place of a file, is looked for first.
//! *Cut off*: git makes the stash first and cleans the working tree after it, and it drops a stash only after it was brought back whole. If it fails between
//! the two, the changes are brought back; if they can't be, the failure names the stash that has them.

use asya_for_git_model::{BranchName, Failure, FailureKind, ObjectId, RepoPath, Revision, StashOrigin, Status};

use super::{Control, Course, NO_FOLDER_RENAMES, Takes, dirty, keep::Record, nothing_waits, portions};
use crate::{
    Repository, STASH_MARK, bytes,
    failure::of_system,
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
    /// set, `Conflicts` while a merge or the like waits, `WouldOverwrite` with files that a stash would not keep: ignored ones where a tracked file was, and
    /// those of which only the name was added (`git add --intent-to-add`). The changes are where they were then.
    pub async fn stash(&self, replace: bool, control: &Control) -> Result<ObjectId, Failure> {
        Course::begin(self, control).await?.stash(replace).await
    }

    /// Brings a stash back. One of ours goes then; one that was made elsewhere stays.
    ///
    /// # Errors
    /// `WouldOverwrite` if files have changes, or new files, also ignored ones, stand where the stash has some; `Conflicts` if it came back but has to be solved: the stash is kept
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
    async fn stash(&self, replace: bool) -> Result<ObjectId, Failure> {
        let status = self.status().await?;
        nothing_waits(&status)?;
        let (stash, old) = self.put_aside(&status, replace).await?;
        if let Some(old) = old
            && let Err(failure) = self.drop_stash(&old).await
        {
            self.stash_back(&stash).await?;
            return Err(failure);
        }
        Ok(stash)
    }

    /// Puts all changes aside. The one the branch had before is still there: whoever is done with everything else drops it as the last thing.
    pub(super) async fn put_aside(&self, status: &Status, replace: bool) -> Result<(ObjectId, Option<ObjectId>), Failure> {
        if status.head.commit().is_none() || status.changes.is_empty() {
            return Err(Failure::new(FailureKind::NothingToCommit));
        }
        let old = self.stash_of(status.head.branch()).await?;
        if let (Some(_), false, Some(branch)) = (&old, replace, status.head.branch()) {
            return Err(Failure::new(FailureKind::Exists(branch.to_string())));
        }
        self.can_be_put_aside(status, true).await?;
        // Without a branch it carries no name of one, and so it is one of those that we never touch unasked.
        let message = message_for(status.head.branch());
        Ok((self.push_stash(&message, true).await?, old))
    }

    /// Makes one of everything that changed. [`can_be_put_aside`](Self::can_be_put_aside) has to be asked before.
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
            (Err(failure), None) => Err(failure),
            // It was made, and then a file could not be taken away or written: some changes are gone from the disk and some are not.
            (Err(failure), Some(stash)) => {
                if self.stash_back(&stash).await.is_ok() {
                    Err(failure)
                } else {
                    let details = format!("{}\nThe changes are kept in the stash {stash}.", failure.details);
                    Err(Failure { details, ..failure })
                }
            }
        }
    }

    /// Files that Git does not know and that stand where this stash has some. Git writes over an ignored one without a word, and it stops at others when a part
    /// has come back already.
    pub(super) async fn in_the_way_of_stash(&self, stash: &ObjectId) -> Result<Vec<RepoPath>, Failure> {
        self.unknown(self.repository.stash_files(stash).await?).await
    }

    /// Brings one back and leaves it in the list. This is also a way back after the user stopped something, so it is not stopped itself. What was staged is
    /// staged again; if that does not fit any more, only the files come back.
    pub(super) async fn unstash(&self, stash: &ObjectId) -> Result<(), Failure> {
        let files = self.in_the_way_of_stash(stash).await?;
        if !files.is_empty() {
            return Err(Failure::new(FailureKind::WouldOverwrite(files)));
        }
        let was_clean = dirty(&self.status().await?).is_empty();
        let apply = |index: bool| {
            let command = self.changing("stash").setting(NO_FOLDER_RENAMES).option("apply");
            if index { command.option("--index") } else { command }.value(stash)
        };
        let Err(failure) = apply(true).done().await else { return Ok(()) };
        if failure.details.contains("Try without --index") {
            return apply(false).done().await.map(|_| ());
        }
        // Where it was made, all of it fits, and still git stops at a folder that took the place of a file.
        if was_clean && self.at(None).await? == self.repository.parents(stash).await?.into_iter().next() {
            return self.bring_back(stash).await;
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

    /// Puts one that was only made on the way into the list, as that of the branch if it has none.
    pub(super) async fn list_stash(&self, stash: &ObjectId, branch: Option<&BranchName>) -> Result<(), Failure> {
        let message = if self.stash_of(branch).await?.is_some() { message_for(None) } else { message_for(branch) };
        self.tidy("stash").option("store").value(&Words("--message")).value(&Raw(&message)).value(stash).done().await?;
        Ok(())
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

    /// Brings one back where it was made: every file that stands as the commit below it has it, or is missing, gets what the stash has of it. Nothing else is
    /// written. `git stash apply` would refuse where some changes are still on the disk, and it can't bring back a folder that took the place of a file.
    async fn bring_back(&self, stash: &ObjectId) -> Result<(), Failure> {
        let parents = self.repository.parents(stash).await?;
        let (Some(base), Some(staged)) = (parents.first(), parents.get(1)) else {
            return Err(Failure::new(FailureKind::ChangedMeanwhile));
        };
        self.put_back(Some(stash), base, &[]).await?;
        if let Some(new) = parents.get(2) {
            let root = self.repository.layout().root.as_deref();
            let is_missing =
                |file: &RepoPath| root.and_then(|root| bytes::in_folder(root, file)).is_some_and(|place| place.symlink_metadata().is_err());
            let command = self.repository.command("ls-tree").options(&["-r", "-z", "--name-only", "--full-tree"]);
            let mut missing = parse_paths(&command.value(&Revision::Object(new.clone())).done().await?.stdout)?;
            missing.retain(is_missing);
            self.make_way(stash, &missing).await?;
            self.put_entries(&self.entries(Some(new), &missing).await?).await?;
            self.write_files(&missing).await?;
        }
        self.read_into_index(staged).await?;
        self.refresh().await;
        // A file that git wrote only half is neither as it was nor as it is in the stash.
        let (changed, differ) = (self.repository.stashed_files(stash, false).await?, self.differ_from(stash).await?);
        let differ: Vec<_> = changed.into_iter().filter(|file| differ.binary_search(file).is_ok()).collect();
        if differ.is_empty() { Ok(()) } else { Err(Failure::new(FailureKind::WouldOverwrite(differ))) }
    }

    /// Where a folder took the place of a file, git puts the file back when it puts the folder aside, and notes nowhere that it was gone. So it has to go again,
    /// and it does only if it is what the stash has of it.
    async fn make_way(&self, stash: &ObjectId, files: &[RepoPath]) -> Result<(), Failure> {
        let Some(root) = &self.repository.layout().root else { return Ok(()) };
        let folders = files.iter().flat_map(|file| {
            let name = file.as_bytes();
            name.iter().enumerate().filter(|(_, byte)| **byte == b'/').filter_map(|(end, _)| RepoPath::new(&name[..end]).ok())
        });
        let is_file = |folder: &RepoPath| {
            bytes::in_folder(root, folder).and_then(|place| place.symlink_metadata().ok()).is_some_and(|found| !found.is_dir())
        };
        let mut in_the_way: Vec<_> = folders.filter(is_file).collect();
        in_the_way.sort();
        in_the_way.dedup();
        if in_the_way.is_empty() {
            return Ok(());
        }
        let (known, differ) = (self.entries(Some(stash), &in_the_way).await?, self.differ_from(stash).await?);
        for file in in_the_way {
            let is_kept = known.get(&file).is_some_and(Option::is_some) && differ.binary_search(&file).is_err();
            if let Some(place) = bytes::in_folder(root, &file).filter(|_| is_kept) {
                std::fs::remove_file(&place).map_err(|error| of_system(&place, &error))?;
            }
        }
        Ok(())
    }

    /// Brings one back that was only made on the way. It stays in the list, if it is in it.
    pub(super) async fn give_back(&self, stash: &ObjectId) -> Result<(), Failure> {
        let base = self.repository.parents(stash).await?.into_iter().next();
        if self.at(None).await? == base { self.bring_back(stash).await } else { self.unstash(stash).await }
    }

    /// Undoes a stash that was only made on the way: all of it is back in the files after that.
    pub(super) async fn stash_back(&self, stash: &ObjectId) -> Result<(), Failure> {
        self.give_back(stash).await?;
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
