//! What git passes over in the working tree, as git itself says: for a watch, which has to answer from memory.

use std::collections::HashSet;

use asya_for_git_model::{Failure, RepoPath};

use crate::{Repository, run::End};

/// The answer is read up to here. A folder that is ignored is one entry, whatever is in it.
const LIMIT: usize = 32 << 20;

/// The files and folders that are ignored, at one moment.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct IgnoredPaths {
    /// Ignored with all that is in them. None has a file in it that git follows.
    folders: HashSet<Box<[u8]>>,
    files: HashSet<Box<[u8]>>,
    is_cut_off: bool,
}

impl IgnoredPaths {
    /// Whether this path is ignored, by itself or with a folder above it. One that was not there when git was asked is not, even if a rule is for it.
    #[must_use]
    pub fn has(&self, path: &RepoPath, is_folder: bool) -> bool {
        let path = path.as_bytes();
        let all = if is_folder { &self.folders } else { &self.files };
        let slashes = path.iter().enumerate().filter(|(_, byte)| **byte == b'/');
        all.contains(path) || (!self.folders.is_empty() && slashes.map(|(at, _)| &path[..at]).any(|above| self.folders.contains(above)))
    }

    /// Whether the same folders are ignored in both.
    #[must_use]
    pub fn has_same_folders(&self, other: &Self) -> bool {
        self.folders == other.folders
    }

    /// There are more than were read. Each that is here is right.
    #[must_use]
    pub fn is_cut_off(&self) -> bool {
        self.is_cut_off
    }
}

impl Repository {
    /// What is ignored in the working tree now.
    ///
    /// # Errors
    /// If git fails, as for a bare repository.
    pub async fn ignored_paths(&self) -> Result<IgnoredPaths, Failure> {
        // `matching` names a folder that a rule is for and not what is in it, and never one that has a followed file.
        let options = ["--porcelain=v2", "-z", "--untracked-files=all", "--ignored=matching", "--ignore-submodules=all", "--no-renames"];
        let answer = self.command("status").options(&options).limit(LIMIT).run().await?;
        let is_cut_off = answer.end == End::Full;
        if !is_cut_off && answer.code != Some(0) {
            return Err(self.explained(&answer.stdout, &answer.stderr));
        }
        Ok(parse(&answer.stdout, is_cut_off))
    }
}

/// Only what begins with `! ` is asked for. Without renames every entry is one piece.
fn parse(answer: &[u8], is_cut_off: bool) -> IgnoredPaths {
    let mut found = IgnoredPaths { is_cut_off, ..IgnoredPaths::default() };
    // What stands behind the last NUL is nothing, or the half of an entry.
    let whole = answer.iter().rposition(|&byte| byte == 0).map_or(&[][..], |end| &answer[..end]);
    for path in whole.split(|&byte| byte == 0).filter_map(|entry| entry.strip_prefix(b"! ")) {
        match path.strip_suffix(b"/") {
            Some(folder) => found.folders.insert(folder.into()),
            None => found.files.insert(path.into()),
        };
    }
    found
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn path(name: &str) -> RepoPath {
        RepoPath::new(name).unwrap()
    }

    #[test]
    fn a_folder_goes_with_all_that_is_in_it() {
        let found = parse(b"? new\0! target/\0! a/b.log\0", false);
        for (name, is_folder, is_ignored) in [
            ("target", true, true),
            ("target/debug", true, true),
            ("target/debug/x", false, true),
            ("a/b.log", false, true),
            // Other things that only look like it.
            ("target", false, false),
            ("target2", true, false),
            ("a", true, false),
            ("a/b.log", true, false),
            ("new", false, false),
        ] {
            assert_eq!(found.has(&path(name), is_folder), is_ignored, "{name}");
        }
    }

    #[test]
    fn half_an_entry_is_none() {
        let found = parse(b"! one/\0! two/thr", true);
        assert!(found.is_cut_off() && found.has(&path("one"), true) && !found.has(&path("two/thr"), false));
        assert_eq!(parse(b"! one", true), IgnoredPaths { is_cut_off: true, ..IgnoredPaths::default() });
    }

    proptest! {
        #[test]
        fn any_answer_is_read(answer in prop::collection::vec(prop::sample::select(b"!? /a\0\xff".to_vec()), 0..60)) {
            let found = parse(&answer, false);
            prop_assert!(!found.has(&path("z"), true));
        }
    }
}
