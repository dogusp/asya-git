//! Throwing changes away.
//!
//! *Can lose*: the changes themselves. The files go to the trash first; only where there is none, and only on the user's word, are they gone for good.
//! What was staged of them is behind an [`Undo`](super::Undo).
//! *Cut off*: each file is still there, in the trash, or back at the last commit. Nothing is written over: git writes a file only where none is.

use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
    pin::Pin,
};

use asya_for_git_diff::discard_patch;
use asya_for_git_model::{Change, ChangeKind, Chosen, Failure, FailureKind, RepoPath, Tracking};

use super::{Control, Course, Takes, commit::no_patch, index::SUBMODULE, met, nothing_waits};
use crate::{ReadDiff, Repository, Seen, bytes, failure::of_system};

/// What became of files that were to go to the trash.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Trashed {
    /// These are still where they were: there is no trash for them, or the system did not allow it.
    pub stayed: Vec<PathBuf>,
}

/// Moves files, folders and links to the trash of the system. A link goes itself, not what it leads to.
pub type ToTrash = dyn Fn(Vec<PathBuf>) -> Pin<Box<dyn Future<Output = Trashed> + Send>> + Send + Sync;

/// Where discarded files go.
#[derive(Clone, Copy)]
pub enum Gone<'a> {
    /// To the trash.
    Trash(&'a ToTrash),
    /// Nowhere: the user was told that there is no trash and said yes.
    ForGood,
}

/// What was discarded.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Discarded {
    /// Takes back what was staged of them.
    pub undo: Option<u64>,
    /// There is no trash for these. Nothing of them was changed; the user has to be asked before [`Gone::ForGood`].
    pub no_trash: Vec<RepoPath>,
}

impl Repository {
    /// Throws away all changes of these files: they are as in the last commit then, or not there.
    ///
    /// # Errors
    /// `ChangedMeanwhile` if one of them has no such change any more, `WouldOverwrite` for a submodule with changes in it, which have to be discarded there,
    /// and if a file that nobody chose stands where an old name comes back, `Conflicts` during a merge and the like. Nothing was changed then.
    pub async fn discard(&self, changes: &[Change], gone: Gone<'_>, control: &Control) -> Result<Discarded, Failure> {
        Course::begin(self, control).await?.discard(changes, gone).await
    }

    /// Throws away chosen lines of a file, for each hunk of this diff the places of its lines. The whole file goes to the trash as it was.
    ///
    /// # Errors
    /// `ChangedMeanwhile` if the file is not the one shown. Nothing was changed then.
    pub async fn discard_lines(
        &self,
        diff: &ReadDiff,
        lines: &[Vec<usize>],
        gone: Gone<'_>,
        control: &Control,
    ) -> Result<Discarded, Failure> {
        Course::begin(self, control).await?.discard_lines(diff, lines, gone).await
    }
}

impl Course<'_> {
    async fn discard(&self, changes: &[Change], gone: Gone<'_>) -> Result<Discarded, Failure> {
        let Some(root) = self.repository.layout().root.clone() else { return Ok(Discarded::default()) };
        let status = self.status().await?;
        nothing_waits_but_conflicts(&status)?;
        let chosen: HashSet<_> = changes.iter().map(|change| &change.path).collect();
        // Fresh ones: what was a new name can be an old one by now.
        let now: Vec<_> = status.changes.iter().filter(|change| chosen.contains(&change.path)).cloned().collect();
        let same = |change: &Change| now.iter().any(|now| (&now.path, &now.from, now.kind) == (&change.path, &change.from, change.kind));
        if !changes.iter().all(same) {
            return Err(Failure::new(FailureKind::ChangedMeanwhile));
        }
        let inside: Vec<_> = now
            .iter()
            .filter(|change| change.kind != ChangeKind::Added && change.submodule.is_some_and(|state| state.changes || state.untracked))
            .map(|change| change.path.clone())
            .collect();
        if !inside.is_empty() {
            return Err(Failure::new(FailureKind::WouldOverwrite(inside)));
        }
        // An old name comes back, and somebody has put something else there since.
        let taken: Vec<_> = now
            .iter()
            .filter(|change| change.kind == ChangeKind::Renamed)
            .filter_map(|change| change.from.clone())
            .filter(|from| !chosen.contains(from) && bytes::in_folder(&root, from).is_none_or(|place| place.symlink_metadata().is_ok()))
            .collect();
        if !taken.is_empty() {
            return Err(Failure::new(FailureKind::WouldOverwrite(taken)));
        }
        self.go_on()?;

        // In a conflict there is no tree of the index, and all its versions are in commits.
        let staged = now.iter().any(|change| change.staged) && status.conflicts().next().is_none();
        let kept = if staged { Some(self.keep_index(Takes::Discard).await?) } else { None };
        let mut outcome = Discarded::default();
        let mut went = Vec::new();
        for change in now {
            if self.control.cancel.is_cancelled() {
                break;
            }
            let Some(place) = bytes::in_folder(&root, &change.path) else {
                outcome.no_trash.push(change.path);
                continue;
            };
            // Another commit in a submodule is no file. And under the name of a deleted file there can only be a folder with others in it.
            let has_file = change.kind != ChangeKind::Deleted && (change.submodule.is_none() || change.kind == ChangeKind::Added);
            if !has_file || place.symlink_metadata().is_err() {
                went.push(change);
            } else if throw(place.clone(), gone).await? {
                without_empty_folders(&root, &place);
                went.push(change);
            } else {
                outcome.no_trash.push(change.path);
            }
        }
        // Files that nobody chose stand where one would come back.
        let blocked = |change: &Change| {
            let from = change.from.as_ref().filter(|_| change.kind == ChangeKind::Renamed);
            let is_moved = change.submodule.is_some() && change.kind != ChangeKind::Added;
            !is_moved
                && change.tracking == Tracking::Tracked
                && std::iter::once(&change.path).chain(from).any(|name| met(&root, name).is_some())
        };
        let (blocked, went): (Vec<_>, Vec<_>) = went.into_iter().partition(blocked);
        let back = self.back_to_commit(&went, status.head.commit()).await;
        // What went is told also if git could not write all of it again.
        if let Some(kept) = kept {
            outcome.undo = Some(self.finish(kept).await?);
        }
        back?;
        self.go_on()?;
        if !blocked.is_empty() {
            return Err(Failure::new(FailureKind::WouldOverwrite(blocked.into_iter().map(|change| change.path).collect())));
        }
        Ok(outcome)
    }

    /// Lets the index and the disk say of these files what the commit says. None of them is on the disk now.
    async fn back_to_commit(&self, changes: &[Change], commit: Option<&asya_for_git_model::ObjectId>) -> Result<(), Failure> {
        let known = |change: &&Change| change.tracking == Tracking::Tracked;
        let names: Vec<_> = changes.iter().filter(known).flat_map(|change| {
            let from = change.from.clone().filter(|_| change.kind == ChangeKind::Renamed);
            std::iter::once(change.path.clone()).chain(from)
        });
        let names: Vec<_> = names.collect();
        let entries = self.entries(commit, &names).await?;
        self.put_entries(&entries).await?;
        let of = |submodule: bool| {
            let is = move |mode: u32| (mode == SUBMODULE) == submodule;
            entries
                .iter()
                .filter(move |(_, entry)| entry.as_ref().is_some_and(|(mode, _)| is(*mode)))
                .map(|(name, _)| name.clone())
                .collect::<Vec<_>>()
        };
        self.write_files(&of(false)).await?;
        for submodule in of(true) {
            // It refuses by itself if something in there would be lost, and what was checked out stands in the log of the submodule.
            self.changing("submodule").options(&["update", "--checkout", "--no-fetch"]).path(&submodule).done().await?;
        }
        Ok(())
    }

    async fn discard_lines(&self, diff: &ReadDiff, lines: &[Vec<usize>], gone: Gone<'_>) -> Result<Discarded, Failure> {
        let changed = || Failure::new(FailureKind::ChangedMeanwhile);
        let file = diff.file();
        if !diff.lines_can_be_chosen() {
            return Err(changed());
        }
        let status = self.status().await?;
        nothing_waits(&status)?;
        let patch = discard_patch(file, &Chosen::Lines(lines.to_vec())).map_err(no_patch)?;
        let Some(patch) = patch else { return Ok(Discarded::default()) };
        let root = self.repository.layout().root.as_deref();
        let place = root.and_then(|root| bytes::in_folder(root, &file.path)).ok_or_else(changed)?;
        // A file that is gone comes back in part: there is nothing to throw away.
        let is_there = matches!(diff.seen(), Some(Seen::File { .. }));

        let space = self.space()?;
        let copy = space.path().join("copy");
        if is_there {
            fs::copy(&place, &copy).map_err(|error| of_system(&place, &error))?;
        }
        if !self.repository.is_as_seen(diff).await? {
            return Err(changed());
        }
        self.go_on()?;
        let change = status.changes.iter().find(|change| change.path == file.path).ok_or_else(changed)?;
        let staged = change.staged;
        let kept = if staged { Some(self.keep_index(Takes::Discard).await?) } else { None };
        if is_there {
            // The file itself goes, so that the trash knows where it belongs, and its copy takes the place.
            if matches!(gone, Gone::Trash(_)) && !throw(place.clone(), gone).await? {
                if let Some(kept) = &kept {
                    self.forget(kept).await?;
                }
                return Ok(Discarded { undo: None, no_trash: vec![file.path.clone()] });
            }
            if matches!(gone, Gone::Trash(_)) {
                put(&copy, &place).map_err(|error| of_system(&place, &error))?;
            }
        }
        let command = self.changing("apply").options(&["--whitespace=nowarn", "--no-ignore-whitespace", "-"]).input(patch);
        let applied = command.done().await;
        if applied.is_ok() && staged {
            // The index still has the lines. In this app only the files count.
            let names: Vec<_> = std::iter::once(file.path.clone()).chain(file.from.clone()).collect();
            let entries = self.entries(status.head.commit(), &names).await?;
            self.put_entries(&entries).await?;
        }
        let undo = match kept {
            Some(kept) if applied.is_ok() => Some(self.finish(kept).await?),
            Some(kept) => {
                self.forget(&kept).await?;
                None
            }
            None => None,
        };
        applied.map_err(|failure| match failure.kind {
            FailureKind::Unknown => Failure { kind: FailureKind::ChangedMeanwhile, ..failure },
            _ => failure,
        })?;
        Ok(Discarded { undo, no_trash: Vec::new() })
    }
}

/// During a merge, "as in the last commit" is one of the two sides, and that is chosen elsewhere. Conflicts without one, as after a stash, can be thrown
/// away.
fn nothing_waits_but_conflicts(status: &asya_for_git_model::Status) -> Result<(), Failure> {
    if status.operation.is_some() { nothing_waits(status) } else { Ok(()) }
}

/// Takes away the folders a file stood in, as git does. One with anything in it stays.
fn without_empty_folders(root: &Path, file: &Path) {
    for folder in file.ancestors().skip(1).take_while(|folder| *folder != root) {
        if fs::remove_dir(folder).is_err() {
            break;
        }
    }
}

/// Whether it is not there any more.
pub(super) async fn throw(place: PathBuf, gone: Gone<'_>) -> Result<bool, Failure> {
    match gone {
        Gone::Trash(to_trash) => {
            to_trash(vec![place.clone()]).await;
            // What counts is the disk.
            Ok(place.symlink_metadata().is_err())
        }
        Gone::ForGood => {
            let named = place.clone();
            let removed = tokio::task::spawn_blocking(move || {
                if place.symlink_metadata()?.is_dir() { fs::remove_dir_all(&place) } else { fs::remove_file(&place) }
            });
            match removed.await.unwrap_or_else(|error| Err(io::Error::other(error))) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => Err(of_system(&named, &error)),
                _ => Ok(true),
            }
        }
    }
}

/// Moves a file to a place where none is. If there is one by now, somebody else wrote it, and it stays.
fn put(from: &Path, to: &Path) -> io::Result<()> {
    match fs::hard_link(from, to) {
        Ok(()) => fs::remove_file(from),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Err(error),
        // Not every disk has a second name for a file.
        Err(_) if to.symlink_metadata().is_err() => fs::rename(from, to),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_put_only_where_none_is() {
        let folder = tempfile::tempdir().unwrap();
        let (from, to) = (folder.path().join("from"), folder.path().join("to"));
        fs::write(&from, "a").unwrap();
        put(&from, &to).unwrap();
        assert!(!from.exists() && fs::read(&to).unwrap() == b"a");
        fs::write(&from, "b").unwrap();
        assert!(put(&from, &to).is_err());
        assert_eq!((fs::read(&from).unwrap(), fs::read(&to).unwrap()), (b"b".to_vec(), b"a".to_vec()));
    }

    #[tokio::test]
    async fn what_a_trash_says_is_not_believed() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("file");
        fs::write(&file, "a").unwrap();
        let does_nothing = |_: Vec<PathBuf>| -> Pin<Box<dyn Future<Output = Trashed> + Send>> { Box::pin(async { Trashed::default() }) };
        assert!(!throw(file.clone(), Gone::Trash(&does_nothing)).await.unwrap());
        assert!(throw(file.clone(), Gone::ForGood).await.unwrap() && !file.exists());
        assert!(throw(file, Gone::ForGood).await.unwrap());
    }
}
