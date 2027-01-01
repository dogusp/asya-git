//! The folders of a repository: `git worktree list --porcelain -z` (2.36).

use asya_for_git_model::{Failure, Head, RefName, Worktree, WorktreeState};

use crate::{
    Repository,
    bytes::{self, Malformed},
};

impl Repository {
    /// All worktrees, the main one first.
    ///
    /// # Errors
    /// If git fails.
    pub async fn worktrees(&self) -> Result<Vec<Worktree>, Failure> {
        let answer = self.command("worktree").options(&["list", "--porcelain", "-z"]).done().await?;
        let mut worktrees = parse(&answer.stdout)?;
        for worktree in &mut worktrees {
            // Git tells it only for those that `prune` would take away.
            if worktree.state == WorktreeState::Ready && !worktree.folder.is_dir() {
                worktree.state = WorktreeState::Missing;
            }
        }
        Ok(worktrees)
    }
}

/// Lines of `label value` that end with NUL; an empty one ends a worktree.
pub(super) fn parse(answer: &[u8]) -> Result<Vec<Worktree>, Malformed> {
    let mut worktrees = Vec::new();
    let mut lines = Vec::new();
    if answer.is_empty() {
        return Ok(worktrees);
    }
    // What follows the last NUL is no line.
    let answer = answer.strip_suffix(b"\0").ok_or(Malformed("a worktree was cut off"))?;
    for line in answer.split(|&byte| byte == 0) {
        if !line.is_empty() {
            lines.push(line);
        } else if !lines.is_empty() {
            let main = worktrees.is_empty();
            worktrees.push(one(&lines, main)?);
            lines.clear();
        }
    }
    if lines.is_empty() { Ok(worktrees) } else { Err(Malformed("a worktree was cut off")) }
}

fn one(lines: &[&[u8]], main: bool) -> Result<Worktree, Malformed> {
    let (mut folder, mut commit, mut branch, mut bare, mut state) = (None, None, None, false, WorktreeState::Ready);
    for &line in lines {
        let (label, value) = bytes::split_once(line, b' ').unwrap_or((line, b""));
        match label {
            b"worktree" => folder = bytes::path(value),
            b"HEAD" => commit = bytes::id(value),
            b"branch" => branch = Some(RefName::new(value).map_err(|_| Malformed("the branch of a worktree"))?),
            b"bare" => bare = true,
            b"locked" => state = WorktreeState::Locked((!value.is_empty()).then(|| bytes::text(value))),
            // A locked one may stand on a disk that is not plugged in: that it is locked says more.
            b"prunable" if state == WorktreeState::Ready => state = WorktreeState::Missing,
            _ => {}
        }
    }
    let head = match (branch.and_then(|name| name.branch()), commit) {
        (Some(branch), Some(commit)) => Some(Head::Branch(branch, commit)),
        (Some(branch), None) => Some(Head::Unborn(branch)),
        (None, Some(commit)) => Some(Head::Detached(commit)),
        (None, None) => None,
    };
    Ok(Worktree { folder: folder.ok_or(Malformed("a worktree without a folder"))?, head: head.filter(|_| !bare), main, state })
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use proptest::prelude::*;

    use super::*;

    const ID: &str = "7c41e9a0b1c2d3e4f5061728394a5b6c7d8e9f00";

    #[test]
    fn every_kind_is_read() {
        let none = "0".repeat(40);
        let answer = format!(
            "worktree /a\0HEAD {ID}\0branch refs/heads/main\0\0\
             worktree /b c\nd\0HEAD {ID}\0detached\0locked why\nnot\0\0\
             worktree /e\0HEAD {none}\0branch refs/heads/new\0prunable gitdir file points to non-existent location\0\0\
             worktree /f\0HEAD {ID}\0detached\0locked\0prunable x\0\0"
        );
        let read = parse(answer.as_bytes()).unwrap();
        assert_eq!(read.iter().map(|tree| tree.main).collect::<Vec<_>>(), [true, false, false, false]);
        assert!(matches!(&read[0].head, Some(Head::Branch(name, _)) if name.to_string() == "main"));
        assert_eq!(read[1].folder, Path::new("/b c\nd"));
        assert_eq!(read[1].state, WorktreeState::Locked(Some("why\nnot".into())));
        assert!(matches!(&read[2].head, Some(Head::Unborn(_))));
        assert_eq!(read[2].state, WorktreeState::Missing);
        assert_eq!(read[3].state, WorktreeState::Locked(None));
    }

    #[test]
    fn a_bare_one_has_nothing_out() {
        let read = parse(b"worktree /a.git\0bare\0\0").unwrap();
        assert_eq!((read[0].head.clone(), read[0].main), (None, true));
    }

    #[test]
    fn half_an_answer_is_refused() {
        assert_eq!(parse(b"").unwrap(), []);
        for text in ["worktree /a\0bare\0", "bare\0\0", "worktree /a\0branch x\0\0"] {
            assert!(parse(text.as_bytes()).is_err(), "{text:?}");
        }
    }

    proptest! {
        #[test]
        fn nothing_breaks_it(bytes in proptest::collection::vec(any::<u8>(), 0..60), text in "((worktree|HEAD|branch|locked|bare|x)( [a-z/]{0,5})?\\x00{1,2}){0,6}") {
            let _ = (parse(&bytes), parse(text.as_bytes()));
        }
    }
}
