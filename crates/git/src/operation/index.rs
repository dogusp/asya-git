//! Indexes: the user's own, and one of ours for a moment.
//!
//! What the user staged in a terminal is work like any other. A commit is put together in an index of ours (`GIT_INDEX_FILE`), a copy of the user's, so
//! that git finds in it which files it has read already. The user's own is only changed after the commit is there, and only for the files that went in.

use std::{collections::HashMap, path::PathBuf};

use asya_for_git_model::{Failure, ObjectId, RepoPath, Revision};
use tempfile::TempDir;

use super::{Course, listed, portions};
use crate::{
    bytes::{self, Malformed},
    failure::of_system,
    run::Command,
};

/// What stands in a tree or an index under a name: a mode and an object. None for nothing.
pub(super) type Entry = Option<(u32, ObjectId)>;

/// An index of ours. It goes with its folder.
pub(super) struct OwnIndex {
    space: TempDir,
}

impl OwnIndex {
    fn file(&self) -> PathBuf {
        self.space.path().join("index")
    }

    pub(super) fn with(&self, command: Command) -> Command {
        command.variable("GIT_INDEX_FILE", self.file())
    }
}

impl Course<'_> {
    /// A copy of the user's index.
    pub(super) async fn own_index(&self) -> Result<OwnIndex, Failure> {
        let own = OwnIndex { space: self.space()? };
        let (from, to) = (self.repository.layout().git_dir.join("index"), own.file());
        match std::fs::copy(&from, &to) {
            Ok(_) => {}
            // Nothing was ever added.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(of_system(&from, &error)),
        }
        Ok(own)
    }

    /// Makes an index say what a commit says, or nothing at all. What it knows about the files on the disk stays in it.
    pub(super) async fn reset_index(&self, index: &OwnIndex, to: Option<&ObjectId>) -> Result<(), Failure> {
        let command = index.with(self.tidy("read-tree"));
        match to {
            Some(commit) => command.option("--reset").value(&Revision::Object(commit.clone())).done().await?,
            None => command.option("--empty").done().await?,
        };
        Ok(())
    }

    /// The tree of what is staged in the user's index. It fails while files are in conflict.
    pub(super) async fn staged_tree(&self) -> Result<ObjectId, Failure> {
        let own = self.own_index().await?;
        self.tree_of(&own).await
    }

    pub(super) async fn tree_of(&self, index: &OwnIndex) -> Result<ObjectId, Failure> {
        let answer = index.with(self.tidy("write-tree")).done().await?;
        Ok(bytes::id(bytes::one_answer(&answer.stdout)).ok_or(Malformed("the tree of an index"))?)
    }

    /// What is staged, with these files as they stand on the disk now: a tree that keeps what a conflict was solved with, or what a reset takes away.
    pub(super) async fn tree_with_disk(&self, files: &[RepoPath]) -> Result<ObjectId, Failure> {
        let own = self.own_index().await?;
        self.take_from_disk(Some(&own), files).await?;
        self.tree_of(&own).await
    }

    /// Puts these files into an index as they stand on the disk; one that is gone is taken out. `update-index` takes names as they are, no patterns, and
    /// asks no `.gitignore`.
    pub(super) async fn take_from_disk(&self, index: Option<&OwnIndex>, files: &[RepoPath]) -> Result<(), Failure> {
        if files.is_empty() {
            return Ok(());
        }
        let command = || {
            let command = self.command("update-index").options(&["--add", "--remove", "--replace", "-z", "--stdin"]).input(listed(files));
            match index {
                Some(index) => index.with(command),
                None => command,
            }
        };
        self.unlocked(command).await?;
        Ok(())
    }

    /// Takes names out of an index of ours, whatever stands on the disk.
    pub(super) async fn take_out_of(&self, index: &OwnIndex, files: &[RepoPath]) -> Result<(), Failure> {
        if !files.is_empty() {
            index.with(self.tidy("update-index")).options(&["--force-remove", "-z", "--stdin"]).input(listed(files)).done().await?;
        }
        Ok(())
    }

    /// What a commit has under these names.
    pub(super) async fn entries(&self, commit: Option<&ObjectId>, files: &[RepoPath]) -> Result<HashMap<RepoPath, Entry>, Failure> {
        let mut entries: HashMap<_, _> = files.iter().map(|file| (file.clone(), None)).collect();
        let Some(commit) = commit else { return Ok(entries) };
        for names in portions(files) {
            let command = self.repository.command("ls-tree").options(&["-z", "--full-tree"]).value(&Revision::Object(commit.clone()));
            let answer = names.iter().fold(command, Command::path).done().await?;
            for (file, entry) in parse_tree(&answer.stdout)? {
                entries.insert(file, entry);
            }
        }
        Ok(entries)
    }

    /// Writes these entries into the user's index and leaves all others alone. Stages of a conflict under these names go.
    pub(super) async fn put_entries(&self, entries: &HashMap<RepoPath, Entry>) -> Result<(), Failure> {
        if entries.is_empty() {
            return Ok(());
        }
        let nothing = "0".repeat(self.repository.layout().objects.digits());
        let mut lines = Vec::new();
        // First those that go: a folder can become a file.
        for (file, entry) in entries.iter().filter(|(_, entry)| entry.is_none()).chain(entries.iter().filter(|(_, entry)| entry.is_some()))
        {
            let line = match entry {
                Some((mode, id)) => format!("{mode:06o} {id} 0\t"),
                None => format!("0 {nothing}\t"),
            };
            lines.extend([line.as_bytes(), file.as_bytes(), b"\0"].concat());
        }
        self.unlocked(|| self.tidy("update-index").options(&["-z", "--index-info"]).input(lines.clone())).await?;
        self.refresh().await;
        Ok(())
    }

    /// Lets the user's index know again which files it has read, so that the next status is quick. Nothing depends on it.
    pub(super) async fn refresh(&self) {
        let _ = self.tidy("update-index").options(&["-q", "--refresh"]).run().await;
    }

    /// Writes files out of the user's index to the disk. One that is there already is never written over: git says so and leaves it.
    pub(super) async fn write_files(&self, files: &[RepoPath]) -> Result<(), Failure> {
        if files.is_empty() {
            return Ok(());
        }
        self.unlocked(|| self.changing("checkout-index").options(&["-u", "-z", "--stdin"]).input(listed(files))).await?;
        Ok(())
    }

    /// After a change of the working tree was cut off or failed in the middle, git has let go of its lock but may have written some files already. Each that stands on the disk
    /// exactly as the new commit has it, and only such a one, goes back to what the old commit has. `busy` had changes of the user before.
    pub(super) async fn put_back(&self, from: Option<&ObjectId>, to: &ObjectId, busy: &[RepoPath]) -> Result<(), Failure> {
        let Some(root) = self.repository.layout().root.clone() else { return Ok(()) };
        let old = from.map_or_else(|| self.repository.layout().objects.empty_tree(), |id| Revision::Object(id.clone()));
        let changed = self.repository.changed(&[old, Revision::Object(to.clone())], None).await?;
        let mut names: Vec<RepoPath> = changed.into_iter().flat_map(|file| [Some(file.path), file.from]).flatten().collect();
        names.retain(|name| busy.binary_search(name).is_err());
        names.sort();
        names.dedup();
        let new = self.own_index().await?;
        self.reset_index(&new, Some(to)).await?;
        // 1: some differ. That is what is asked.
        new.with(self.tidy("update-index")).options(&["-q", "--refresh"]).run().await?;
        let differ = new.with(self.tidy("diff-files")).options(&["--name-only", "-z", "--no-ext-diff"]).done().await?;
        let mut differ = crate::read::parse_paths(&differ.stdout)?;
        differ.sort();
        let (before, after) = (self.entries(from, &names).await?, self.entries(Some(to), &names).await?);
        let mut back = HashMap::new();
        for name in names {
            let is_file = |entry: &Entry| entry.as_ref().is_some_and(|(mode, _)| *mode != SUBMODULE);
            let (Some(was), Some(is)) = (before.get(&name), after.get(&name)) else { continue };
            let Some(place) = bytes::in_folder(&root, &name) else { continue };
            let there = place.symlink_metadata().is_ok_and(|found| !found.is_dir());
            if is_file(is) && there && differ.binary_search(&name).is_err() {
                std::fs::remove_file(&place).map_err(|error| of_system(&place, &error))?;
                back.insert(name, was.clone());
            } else if is_file(was) && place.symlink_metadata().is_err() {
                // Git takes a file away before it writes the new one.
                back.insert(name, was.clone());
            }
        }
        self.put_entries(&back).await?;
        let files: Vec<_> = back.into_iter().filter(|(_, entry)| entry.as_ref().is_some_and(|(mode, _)| *mode != SUBMODULE)).collect();
        self.write_files(&files.into_iter().map(|(name, _)| name).collect::<Vec<_>>()).await
    }
}

pub(super) const SUBMODULE: u32 = 0o160_000;

/// `mode SP type SP id TAB path NUL`. A folder is no entry of an index.
fn parse_tree(answer: &[u8]) -> Result<Vec<(RepoPath, Entry)>, Malformed> {
    let mut entries = Vec::new();
    for line in answer.split(|&byte| byte == 0).filter(|line| !line.is_empty()) {
        let (what, path) = bytes::split_once(line, b'\t').ok_or(Malformed("a file of a tree"))?;
        let words: Vec<_> = what.split(|&byte| byte == b' ').filter(|word| !word.is_empty()).collect();
        let [mode, kind, id] = words[..] else { return Err(Malformed("a file of a tree")) };
        if kind == b"tree" {
            continue;
        }
        let path = RepoPath::new(path).map_err(|_| Malformed("the path of a file"))?;
        entries.push((path, bytes::mode(mode).zip(bytes::id(id))));
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn files_of_a_tree_are_read() {
        let id = "7c41e9a0b1c2d3e4f5061728394a5b6c7d8e9f00";
        let text = format!("100644 blob {id}\ta b\n\0040000 tree {id}\tfolder\0160000 commit {id}\tsub\0");
        let read = parse_tree(text.as_bytes()).unwrap();
        let entry = |name: &str, mode| (RepoPath::new(name).unwrap(), Some((mode, ObjectId::parse(id).unwrap())));
        assert_eq!(read, [entry("a b\n", 0o100_644), entry("sub", SUBMODULE)]);
        assert_eq!(parse_tree(b""), Ok(Vec::new()));
        assert!(parse_tree(b"100644 blob x").is_err());
    }

    proptest! {
        #[test]
        fn nothing_breaks_it(bytes in proptest::collection::vec(any::<u8>(), 0..80)) {
            let _ = parse_tree(&bytes);
        }
    }
}
