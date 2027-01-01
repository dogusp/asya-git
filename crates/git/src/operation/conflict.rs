//! Solving a conflict.
//!
//! *Can lose*: what stands in the file, where somebody may have solved a part already. It is behind an [`Undo`](super::Undo) that only keeps.
//! *Cut off*: the file is as it was, or it is in that.

use std::fs;

use asya_for_git_model::{Failure, FailureKind, RepoPath, Status};

use super::{
    Control, Course, Takes,
    index::{Entry, SUBMODULE},
    keep::Record,
};
use crate::{
    Repository,
    bytes::{self, Malformed},
    failure::of_system,
};

/// One of the two versions. In a rebase "ours" is what the commits are made after, and "theirs" the commit of the user that is made again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    /// That of what is checked out.
    Ours,
    /// That of what comes in.
    Theirs,
}

/// What became of files that were to be marked as solved.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Solved {
    /// These still have the marks of a conflict in them and were left as they are. The user has to be asked.
    pub marks: Vec<RepoPath>,
}

impl Repository {
    /// Takes one side of a file whole. If that side deleted it, it goes. The answer is the number of the [`Undo`](super::Undo) that keeps the file as it was; what is
    /// solved one after the other shares it, each file in a commit of its own in the order they were solved.
    ///
    /// # Errors
    /// `ChangedMeanwhile` if the file is not in conflict any more.
    pub async fn solve_with(&self, file: &RepoPath, side: Side, control: &Control) -> Result<u64, Failure> {
        let course = Course::begin(self, control).await?;
        in_conflict(&course.status().await?, std::slice::from_ref(file))?;
        let root = self.layout().root.clone().ok_or_else(|| Failure::new(FailureKind::ChangedMeanwhile))?;
        let place = bytes::in_folder(&root, file).ok_or_else(|| Failure::new(FailureKind::AccessDenied(root.clone())))?;
        let entry = course.side_of(file, side).await?;

        // The other files in conflict have no place in a tree, so only this one is written into an empty index.
        let own = course.own_index().await?;
        course.reset_index(&own, None).await?;
        course.take_from_disk(Some(&own), std::slice::from_ref(file)).await?;
        // As a commit from the start: a record of trees would make one for each of them every time it is written.
        let held = course.held(&course.tree_of(&own).await?).await?;
        // Many files are solved one after the other. As one record they don't push out what was done before.
        let kept = if let Some(mut kept) = course.newest(Takes::Solve).await? {
            if !kept.record.kept.contains(&held) {
                kept.record.kept.push(held);
                course.rewrite_record(&mut kept).await?;
            }
            kept
        } else {
            let mut record = Record::new(&course, Takes::Solve);
            record.kept.push(held);
            record.finished = true;
            course.keep(record).await?
        };

        let is_submodule = matches!(entry, Some((SUBMODULE, _)));
        if !is_submodule && place.symlink_metadata().is_ok_and(|found| !found.is_dir()) {
            fs::remove_file(&place).map_err(|error| of_system(&place, &error))?;
        }
        let is_there = entry.is_some();
        course.put_entries(&[(file.clone(), entry)].into()).await?;
        if is_submodule {
            course.changing("submodule").options(&["update", "--checkout", "--no-fetch"]).path(file).done().await?;
        } else if is_there {
            course.write_files(std::slice::from_ref(file)).await?;
        }
        Ok(kept.number)
    }

    /// Takes the files as they stand on the disk; one that is gone is deleted. With `anyway` also those that still have marks in them.
    ///
    /// # Errors
    /// `ChangedMeanwhile` if one of them is not in conflict any more, `Conflicts` with submodules that are not here: for them a side has to be chosen
    /// ([`solve_with`](Self::solve_with)). The others are solved then.
    pub async fn mark_solved(&self, files: &[RepoPath], anyway: bool, control: &Control) -> Result<Solved, Failure> {
        let course = Course::begin(self, control).await?;
        let status = course.status().await?;
        in_conflict(&status, files)?;
        let marked = |file: &RepoPath| {
            let change = status.changes.iter().find(|change| change.path == *file);
            change.and_then(|change| change.conflict).and_then(|conflict| conflict.marks).is_some_and(|marks| marks > 0)
        };
        let (marks, good): (Vec<_>, Vec<_>) = files.iter().cloned().partition(|file| !anyway && marked(file));
        // The folder of a submodule that was not fetched says nothing, so a side has to be chosen.
        let stays = course.take_from_disk(None, &good).await?;
        if stays.is_empty() { Ok(Solved { marks }) } else { Err(Failure::new(FailureKind::Conflicts(stays))) }
    }
}

impl Course<'_> {
    async fn side_of(&self, file: &RepoPath, side: Side) -> Result<Entry, Failure> {
        let answer = self.repository.command("ls-files").options(&["--unmerged", "-z"]).path(file).done().await?;
        let wanted = if side == Side::Ours { b"2" } else { b"3" };
        Ok(parse_stages(&answer.stdout)?
            .into_iter()
            .find(|(stage, path, _)| stage == wanted && path == file)
            .and_then(|(_, _, entry)| entry))
    }
}

fn in_conflict(status: &Status, files: &[RepoPath]) -> Result<(), Failure> {
    let all = files.iter().all(|file| status.conflicts().any(|change| change.path == *file));
    if all { Ok(()) } else { Err(Failure::new(FailureKind::ChangedMeanwhile)) }
}

/// `mode SP id SP stage TAB path NUL`
fn parse_stages(answer: &[u8]) -> Result<Vec<(Vec<u8>, RepoPath, Entry)>, Malformed> {
    let one = |line: &[u8]| {
        let (what, path) = bytes::split_once(line, b'\t')?;
        let words: Vec<_> = what.split(|&byte| byte == b' ').collect();
        let [mode, id, stage] = words[..] else { return None };
        Some((stage.to_vec(), RepoPath::new(path).ok()?, Some((bytes::mode(mode)?, bytes::id(id)?))))
    };
    answer.split(|&byte| byte == 0).filter(|line| !line.is_empty()).map(|line| one(line).ok_or(Malformed("a file in conflict"))).collect()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn stages_are_read() {
        let id = "7c41e9a0b1c2d3e4f5061728394a5b6c7d8e9f00";
        let read = parse_stages(format!("100644 {id} 1\ta b\0100755 {id} 3\ta b\0").as_bytes()).unwrap();
        assert_eq!(
            read.iter().map(|(stage, _, entry)| (&stage[..], entry.as_ref().unwrap().0)).collect::<Vec<_>>(),
            [(&b"1"[..], 0o100_644), (&b"3"[..], 0o100_755)]
        );
        assert!(parse_stages(b"100644 x 1\ta\0").is_err());
    }

    proptest! {
        #[test]
        fn nothing_breaks_it(bytes in proptest::collection::vec(any::<u8>(), 0..80)) {
            let _ = parse_stages(&bytes);
        }
    }
}
