//! Changes put aside.
//!
//! # Which ones are ours
//! A stash of this app is made with the message [`STASH_MARK`] and the name of its branch: `git stash push -m "asya-for-git: main"`. Git writes
//! `On main: asya-for-git: main` into its log then. The name of a branch has no space and no colon in it, so the message can be read in one way only.
//! What does not have exactly this form was made by somebody else and is never touched.

use asya_for_git_model::{BranchName, Failure, ObjectId, RepoPath, Revision, Stash, StashOrigin};

use crate::{
    Repository,
    bytes::{self, Malformed},
};

/// What the message of a stash of this app starts with; the name of its branch follows.
pub const STASH_MARK: &str = "asya-for-git: ";

/// Commit, its parents, when, and the message in the log of the stashes.
const FORMAT: &str = "--format=%H%x00%P%x00%ct%x00%gs";

impl Repository {
    /// All stashes, the newest first. The files are listed for ours only; nobody looks at the others.
    ///
    /// # Errors
    /// If git fails.
    pub async fn stashes(&self) -> Result<Vec<Stash>, Failure> {
        let answer = self.command("stash").options(&["list", "-z", "--no-show-signature", FORMAT]).done().await?;
        let mut stashes = Vec::new();
        for (mut stash, new_files) in parse(&answer.stdout)? {
            if stash.origin != StashOrigin::Elsewhere {
                stash.files = self.stashed_files(&stash.commit, new_files).await?;
            }
            stashes.push(stash);
        }
        Ok(stashes)
    }

    pub(crate) async fn stashed_files(&self, stash: &ObjectId, new_files: bool) -> Result<Vec<RepoPath>, Failure> {
        let changed = self
            .command("diff-tree")
            .options(&["-r", "-z", "--name-only", "--no-renames", "--no-ext-diff"])
            .value(&Revision::Parent(stash.clone(), 1))
            .value(stash)
            .no_paths()
            .done()
            .await?;
        let mut files = parse_paths(&changed.stdout)?;
        if new_files {
            let new =
                self.command("ls-tree").options(&["-r", "-z", "--name-only", "--full-tree"]).value(&Revision::Parent(stash.clone(), 3));
            files.extend(parse_paths(&new.done().await?.stdout)?);
        }
        files.sort();
        files.dedup();
        Ok(files)
    }
}

/// Each stash and whether it has files that were new: those stand in a third parent.
pub(super) fn parse(answer: &[u8]) -> Result<Vec<(Stash, bool)>, Malformed> {
    bytes::records(answer, 4)?
        .into_iter()
        .map(|record| {
            let stash = Stash {
                commit: bytes::id(record[0]).ok_or(Malformed("the commit of a stash"))?,
                origin: origin(record[3]),
                made: bytes::moment(record[2]).0,
                files: Vec::new(),
            };
            Ok((stash, record[1].split(|&byte| byte == b' ').count() == 3))
        })
        .collect()
}

fn origin(message: &[u8]) -> StashOrigin {
    let own = message.strip_prefix(b"On ").and_then(|rest| {
        let end = rest.windows(2).position(|pair| pair == b": ")?;
        Some(&rest[end + 2..])
    });
    own.unwrap_or(message)
        .strip_prefix(STASH_MARK.as_bytes())
        .and_then(|name| BranchName::new(name).ok())
        .map_or(StashOrigin::Elsewhere, StashOrigin::Ours)
}

pub(crate) fn parse_paths(answer: &[u8]) -> Result<Vec<RepoPath>, Malformed> {
    let Some(answer) = answer.strip_suffix(b"\0") else {
        return if answer.is_empty() { Ok(Vec::new()) } else { Err(Malformed("a list of files was cut off")) };
    };
    answer.split(|&byte| byte == 0).map(|path| RepoPath::new(path).map_err(|_| Malformed("the path of a file"))).collect()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const ID: &str = "7c41e9a0b1c2d3e4f5061728394a5b6c7d8e9f00";

    #[test]
    fn ours_are_known_by_their_message() {
        let ours = |name: &str| StashOrigin::Ours(BranchName::new(name).unwrap());
        for (message, wanted) in [
            ("On main: asya-for-git: main", ours("main")),
            ("On side/x: asya-for-git: side/x", ours("side/x")),
            ("On (no branch): asya-for-git: main", ours("main")),
            ("asya-for-git: main", ours("main")),
            ("On main: asya-for-git: main and more", StashOrigin::Elsewhere),
            ("On main: my asya-for-git: main", StashOrigin::Elsewhere),
            ("On main: asya-for-git: ", StashOrigin::Elsewhere),
            ("WIP on main: 7c41e9a Fold", StashOrigin::Elsewhere),
            ("On main: !!GitHub_Desktop<main>", StashOrigin::Elsewhere),
            ("", StashOrigin::Elsewhere),
        ] {
            assert_eq!(origin(message.as_bytes()), wanted, "{message}");
        }
    }

    #[test]
    fn a_list_is_read() {
        let when = 60;
        let answer = format!("{ID}\0{ID} {ID} {ID}\0{when}\0WIP on main\0{ID}\0{ID} {ID}\0{when}\0asya-for-git: a\0");
        let read = parse(answer.as_bytes()).unwrap();
        assert_eq!(read.iter().map(|(_, new_files)| *new_files).collect::<Vec<_>>(), [true, false]);
        assert_eq!(read[1].0.origin, StashOrigin::Ours(BranchName::new("a").unwrap()));
        assert_eq!(parse(b"").unwrap(), []);
        assert!(parse(b"x\0x\0x\0x\0").is_err());
    }

    #[test]
    fn a_name_keeps_its_line_break() {
        let paths = parse_paths(b"\na\0b\n\0").unwrap();
        assert_eq!(paths.iter().map(RepoPath::as_bytes).collect::<Vec<_>>(), [&b"\na"[..], b"b\n"]);
        assert!(parse_paths(b"a").is_err() && parse_paths(b"../a\0").is_err());
    }

    proptest! {
        #[test]
        fn nothing_breaks_them(bytes in proptest::collection::vec(any::<u8>(), 0..60)) {
            let _ = (parse(&bytes), origin(&bytes), parse_paths(&bytes));
        }

        #[test]
        fn every_branch_is_found_again(name in "[a-zé/.-]{1,12}") {
            if let Ok(name) = BranchName::new(name) {
                let message = [&b"On "[..], name.as_bytes(), b": ", STASH_MARK.as_bytes(), name.as_bytes()].concat();
                prop_assert_eq!(origin(&message), StashOrigin::Ours(name));
            }
        }
    }
}
