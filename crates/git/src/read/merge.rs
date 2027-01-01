//! What a merge would do, without doing it: `git merge-tree --write-tree` (2.38). No branch, no index and no file changes; the objects it writes
//! are in no history and `gc` takes them away.

use asya_for_git_model::{Failure, ObjectId, RepoPath, Revision};

use crate::{
    Repository,
    bytes::{self, Malformed},
};

/// What a merge would do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MergePreview {
    /// Git can do it alone: the tree that comes of it.
    Clean(ObjectId),
    /// It needs a decision.
    Conflicts {
        /// What git writes into the working tree then, with marks where both sides changed the same lines.
        tree: ObjectId,
        /// The files that need it. None if Git names none, as when it can't tell where a folder went.
        files: Vec<RepoPath>,
    },
    /// The two have no commit in common.
    Unrelated,
}

impl Repository {
    /// What comes of merging `theirs` into `ours`.
    ///
    /// # Errors
    /// If there is no such revision or git fails.
    pub async fn merge_preview(&self, ours: &Revision, theirs: &Revision) -> Result<MergePreview, Failure> {
        let command = self.command("merge-tree").options(&["--write-tree", "-z", "--name-only", "--no-messages"]);
        let answer = command.value(ours).value(theirs).run().await?;
        match answer.code {
            Some(code @ (0 | 1)) => Ok(parse(&answer.stdout, code == 0)?),
            _ if String::from_utf8_lossy(&answer.stderr).contains("refusing to merge unrelated histories") => Ok(MergePreview::Unrelated),
            _ => Err(self.refused(&answer.stderr)),
        }
    }
}

/// `tree NUL`, then `path NUL` for each file with a conflict. Only the exit code says whether there is one: "directory rename split" has no file.
pub(super) fn parse(answer: &[u8], is_clean: bool) -> Result<MergePreview, Malformed> {
    let (tree, files) = bytes::split_once(answer, 0).ok_or(Malformed("the preview of a merge"))?;
    let tree = bytes::id(tree).ok_or(Malformed("the tree of a merge"))?;
    let mut files = super::stashes::parse_paths(files)?;
    files.sort();
    files.dedup();
    Ok(if is_clean { MergePreview::Clean(tree) } else { MergePreview::Conflicts { tree, files } })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const ID: &str = "7c41e9a0b1c2d3e4f5061728394a5b6c7d8e9f00";

    #[test]
    fn both_ends_are_read() {
        assert_eq!(parse(format!("{ID}\0").as_bytes(), true), Ok(MergePreview::Clean(ObjectId::parse(ID).unwrap())));
        let files = ["a", "b\nc"].map(|name| RepoPath::new(name).unwrap()).to_vec();
        let conflicts = |files| Ok(MergePreview::Conflicts { tree: ObjectId::parse(ID).unwrap(), files });
        assert_eq!(parse(format!("{ID}\0b\nc\0a\0a\0").as_bytes(), false), conflicts(files));
        assert_eq!(parse(format!("{ID}\0").as_bytes(), false), conflicts(Vec::new()));
        for text in ["", "x\0", ID, &format!("{ID}\0a")] {
            assert!(parse(text.as_bytes(), false).is_err(), "{text:?}");
        }
    }

    proptest! {
        #[test]
        fn nothing_breaks_it(bytes in proptest::collection::vec(any::<u8>(), 0..60)) {
            let _ = parse(&bytes, true);
            let _ = parse(&[ID.as_bytes(), b"\0", &bytes].concat(), false);
        }
    }
}
