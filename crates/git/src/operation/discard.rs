//! Throwing changes away.
//!
//! *Can lose*: the changes themselves. The files go to the trash first; only where there is none, and only on the user's word, are they gone for good.
//! What was staged of them is behind an [`Undo`](super::Undo).
//! *Cut off*: each file is still there, in the trash, or back at the last commit. Nothing is written over: git writes a file only where none is, and a file
//! that loses only some lines is made beside the old one and takes its place in one step.

use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
    pin::Pin,
};

use asya_for_git_diff::discard_patch;
use asya_for_git_model::{Change, ChangeKind, Chosen, Failure, FailureKind, RepoPath, Tracking};

use super::{Control, Course, Takes, commit::no_patch, index::SUBMODULE, keep::Record, met, nothing_waits};
use crate::{ReadDiff, Repository, Seen, bytes, failure::of_system, run::Named};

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

/// What was discarded. If it ended before all of it was, this says what stopped it; what is not discarded is still in the status.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Discarded {
    /// Takes back what was staged of them; during a conflict it only keeps that.
    pub undo: Option<u64>,
    /// There is no trash for these. Nothing of them was changed; the user has to be asked before [`Gone::ForGood`].
    pub no_trash: Vec<RepoPath>,
    /// Files that nobody chose stand where these would come back as in the last commit, so they stay deleted, as the status says.
    pub blocked: Vec<RepoPath>,
    /// The user stopped it. What went before that is discarded whole.
    pub cancelled: bool,
    /// Something went wrong after the first file went.
    pub failure: Option<Failure>,
}

impl Repository {
    /// Throws away all changes of these files: they are as in the last commit then, or not there.
    ///
    /// # Errors
    /// `ChangedMeanwhile` if one of them has no such change any more, `WouldOverwrite` for a submodule with changes in it, which have to be discarded there,
    /// and if a file that nobody chose stands where an old name comes back, `Conflicts` during a merge and the like. Nothing was changed then: what goes wrong later
    /// stands in the answer.
    pub async fn discard(&self, changes: &[Change], gone: Gone<'_>, control: &Control) -> Result<Discarded, Failure> {
        Course::begin(self, control).await?.discard(changes, gone).await
    }

    /// Throws away chosen lines of a file, for each hunk of this diff the places of its lines. The whole file goes to the trash as it was. What is left of it is
    /// ready before that.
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

        let staged = now.iter().any(|change| change.staged);
        let conflicts: Vec<_> = status.conflicts().map(|change| change.path.clone()).collect();
        let kept = if !staged {
            None
        } else if conflicts.is_empty() {
            Some(self.keep_index(Takes::Discard).await?)
        } else {
            // An index with conflicts has no tree, and none could bring them back. So what is staged is only kept.
            let mut record = Record::new(self, Takes::Discard);
            record.kept.push(self.tree_with_disk(&conflicts).await?);
            record.finished = true;
            Some(self.keep(record).await?)
        };
        let mut outcome = Discarded::default();
        let mut went = Vec::new();
        for change in now {
            if self.control.cancel.is_cancelled() {
                outcome.cancelled = true;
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
                continue;
            }
            match throw(place.clone(), gone).await {
                Ok(true) => {
                    without_empty_folders(&root, &place);
                    went.push(change);
                }
                Ok(false) => outcome.no_trash.push(change.path),
                Err(failure) => {
                    // The files before this one are gone, and they still go back to the last commit.
                    outcome.failure = Some(failure);
                    break;
                }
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
        outcome.blocked = blocked.into_iter().map(|change| change.path).collect();
        // From here on something went, and that is told whatever else fails.
        let back = self.back_to_commit(&went, status.head.commit()).await;
        outcome.failure = outcome.failure.or(back.err());
        if let Some(kept) = kept {
            outcome.undo = Some(kept.number);
            if conflicts.is_empty() {
                let finished = self.finish(kept).await;
                outcome.failure = outcome.failure.or(finished.err());
            }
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
        let root = self.repository.layout().root.as_deref().ok_or_else(changed)?;
        let place = bytes::in_folder(root, &file.path).ok_or_else(changed)?;
        // A file that is gone comes back in part: there is nothing to throw away.
        let is_there = matches!(diff.seen(), Some(Seen::File { .. }));

        let space = self.space()?;
        let rest = self.without_lines(space.path(), root, &file.path, is_there, patch).await;
        if !self.repository.is_as_seen(diff).await? {
            return Err(changed());
        }
        let rest = rest?;
        self.go_on()?;
        let change = status.changes.iter().find(|change| change.path == file.path).ok_or_else(changed)?;
        let staged = change.staged;
        let kept = if staged { Some(self.keep_index(Takes::Discard).await?) } else { None };
        // The file itself goes to the trash, so that this knows where it belongs. Where there is none, the new one takes its place in one step.
        let goes_first = is_there && (matches!(gone, Gone::Trash(_)) || rest.is_none());
        let went = if goes_first { throw(place.clone(), gone).await } else { Ok(true) };
        if !matches!(went, Ok(true)) {
            if let Some(kept) = &kept {
                self.forget(kept).await?;
            }
            return went.map(|_| Discarded { no_trash: vec![file.path.clone()], ..Discarded::default() });
        }
        let mut outcome = Discarded::default();
        if rest.is_none() {
            without_empty_folders(root, &place);
        }
        if let Some(rest) = rest
            && let Err(error) = bring(&rest, &place, is_there && !goes_first)
        {
            let failure = of_system(&place, &error);
            if goes_first {
                // The whole file is in the trash.
                outcome.failure = Some(failure);
            } else {
                if let Some(kept) = &kept {
                    self.forget(kept).await?;
                }
                return Err(failure);
            }
        }
        if let Some(kept) = kept {
            outcome.undo = Some(kept.number);
            // The index still has the lines. In this app only the files count.
            let index = async {
                let names: Vec<_> = std::iter::once(file.path.clone()).chain(file.from.clone()).collect();
                self.put_entries(&self.entries(status.head.commit(), &names).await?).await?;
                self.finish(kept).await
            };
            outcome.failure = outcome.failure.or(index.await.err());
        }
        Ok(outcome)
    }

    /// The file without these lines, made in a folder of ours: a full disk or a kill leaves the file of the user alone. Git does it, as it knows line ends and
    /// filters; its attributes come along for that. None if nothing is left of the file.
    async fn without_lines(
        &self,
        space: &Path,
        root: &Path,
        file: &RepoPath,
        is_there: bool,
        patch: Vec<u8>,
    ) -> Result<Option<PathBuf>, Failure> {
        let nowhere = || Failure::new(FailureKind::AccessDenied(root.to_path_buf()));
        let files = space.join("files");
        let (from, made) = bytes::in_folder(root, file).zip(bytes::in_folder(&files, file)).ok_or_else(nowhere)?;
        let copied = || {
            fs::create_dir_all(made.parent().unwrap_or(&files))?;
            for folder in from.ancestors().skip(1).take_while(|folder| folder.starts_with(root)) {
                let attributes = folder.join(".gitattributes");
                // Git does not follow a link here either.
                if let (true, Ok(below)) = (attributes.symlink_metadata().is_ok_and(|found| found.is_file()), folder.strip_prefix(root)) {
                    fs::copy(&attributes, files.join(below).join(".gitattributes"))?;
                }
            }
            if is_there { fs::copy(&from, &made).map(|_| ()) } else { Ok(()) }
        };
        copied().map_err(|error: io::Error| of_system(&from, &error))?;
        let named = Named { git_dir: self.repository.layout().git_dir.clone(), root: Some(files.clone()) };
        let command = self.changing("apply").at(&files, Some(&named));
        let command = command.options(&["--whitespace=nowarn", "--no-ignore-whitespace", "-"]).input(patch);
        command.done().await.map_err(|failure| match failure.kind {
            FailureKind::Unknown => Failure { kind: FailureKind::ChangedMeanwhile, ..failure },
            _ => failure,
        })?;
        let is_file = |place: &Path| place.symlink_metadata().is_ok_and(|found| found.is_file());
        if is_there && is_file(&from) && is_file(&made) {
            // Git knows only whether a file can be run. One that nobody else may read stays so.
            let kept = from.metadata().and_then(|found| fs::set_permissions(&made, found.permissions()));
            kept.map_err(|error| of_system(&from, &error))?;
        }
        Ok(Some(made).filter(|made| made.symlink_metadata().is_ok()))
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

/// Brings a file that is ready to its place, over the one that is there or where none is.
fn bring(from: &Path, to: &Path, over: bool) -> io::Result<()> {
    let step = |from: &Path| if over { fs::rename(from, to) } else { put(from, to) };
    let folder = to.parent().ok_or(io::ErrorKind::NotFound)?;
    fs::create_dir_all(folder)?;
    match step(from) {
        Err(error) if error.kind() == io::ErrorKind::CrossesDevices => {
            // Git keeps its own files on another disk. It is copied beside the place first, so that this is still one step.
            let near = tempfile::Builder::new().prefix(".asya-for-git-").tempdir_in(folder)?;
            let copy = near.path().join("file");
            fs::copy(from, &copy)?;
            step(&copy)
        }
        moved => moved,
    }
}

/// Moves a file to a place where none is. If there is one by now, somebody else wrote it, and it stays.
fn put(from: &Path, to: &Path) -> io::Result<()> {
    match fs::hard_link(from, to) {
        Ok(()) => {
            // It is in its place. Its first name is in a folder of ours, which goes anyway; Windows may keep that of a read-only file a little longer.
            let _ = fs::remove_file(from);
            Ok(())
        }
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

    #[test]
    fn a_file_that_is_ready_takes_the_place_of_the_old_one() {
        let folder = tempfile::tempdir().unwrap();
        let (from, to) = (folder.path().join("from"), folder.path().join("a/to"));
        for (content, over) in [("a", false), ("b", true)] {
            fs::write(&from, content).unwrap();
            bring(&from, &to, over).unwrap();
            assert_eq!((fs::read(&to).unwrap(), from.exists()), (content.into(), false));
        }
        fs::write(&from, "c").unwrap();
        assert!(bring(&from, &to, false).is_err());
        assert_eq!(fs::read(&to).unwrap(), b"b");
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
