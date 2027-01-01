//! What differs between two states: which files, and how many lines (`git diff --raw --numstat -z`).

use std::collections::HashMap;

use asya_for_git_model::{ChangeKind, Failure, FailureKind, ObjectId, RepoPath, Revision};

use super::diff::Wanted;
use crate::{
    Repository,
    bytes::{self, Malformed},
    run::Command,
};

/// What is compared with what.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Compared {
    /// The files as they are now with the last commit, whatever stands in the index. New files that Git doesn't know are not in
    /// it, and a file that was only taken out of the index counts as deleted: what has changed is what the status says.
    WorkingTree,
    /// A commit with the one before it; a merge with its first parent; the first commit with nothing.
    Commit(ObjectId),
    /// Two states as they are: from the first to the second. What is before the first commit is nothing, so its parent can be named all the same.
    Between(Revision, Revision),
    /// What the second did since it and the first parted: what a pull request shows.
    SinceParted(Revision, Revision),
    /// A stash with the commit it was made on, its new files included.
    Stash(ObjectId),
}

/// A file that differs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    /// The file.
    pub path: RepoPath,
    /// Its name before, if it was renamed or copied.
    pub from: Option<RepoPath>,
    /// What happened.
    pub kind: ChangeKind,
    /// The modes before and after; none where there is no file.
    pub modes: (Option<u32>, Option<u32>),
    /// Its content before.
    pub old: Option<ObjectId>,
    /// Its content after. None if the file is gone, and for a changed file of the working tree, which is no object yet.
    pub new: Option<ObjectId>,
    /// How many lines are new and how many are gone. None if it is not text, and if a partial clone does not have the contents.
    pub lines: Option<(u32, u32)>,
}

/// A renamed file is only known by a content that is the same: no content has to be read.
pub(super) const ONLY_EXACT_RENAMES: &str = "--find-renames=100%";
/// The options that make `git diff` give the same answer whatever the user has set. All of them are in 2.39.
pub(super) const PLAIN: &[&str] = &["--no-color", "--no-ext-diff", "--no-textconv", "--find-renames", "--submodule=short"];

impl Repository {
    /// The files that differ, in the order of their paths.
    ///
    /// # Errors
    /// If a revision is not there, two histories never met ([`Compared::SinceParted`]), or git fails.
    pub async fn files(&self, compared: &Compared) -> Result<Vec<FileChange>, Failure> {
        let mut files = Vec::new();
        for revisions in self.pairs(compared).await? {
            files.extend(self.changed(&revisions, None).await?);
        }
        files.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(files)
    }

    /// What `git diff` has to be asked for this, one after the other.
    pub(crate) async fn pairs(&self, compared: &Compared) -> Result<Vec<Vec<Revision>>, Failure> {
        let empty = self.layout().objects.empty_tree();
        Ok(match compared {
            Compared::WorkingTree => vec![vec![if self.is_unborn().await? { empty } else { Revision::Head }]],
            Compared::Commit(id) => {
                let before = self.parents(id).await?.into_iter().next().map_or(empty, Revision::Object);
                vec![vec![before, id.clone().into()]]
            }
            Compared::Between(Revision::Parent(id, 1), second) if self.parents(id).await?.is_empty() => vec![vec![empty, second.clone()]],
            Compared::Between(first, second) => vec![vec![first.clone(), second.clone()]],
            Compared::SinceParted(first, second) => vec![vec![Revision::Since(Box::new(first.clone()), Box::new(second.clone()))]],
            Compared::Stash(id) => {
                let mut pairs = vec![vec![Revision::Parent(id.clone(), 1), id.clone().into()]];
                if self.parents(id).await?.len() == 3 {
                    pairs.push(vec![empty, Revision::Parent(id.clone(), 3)]);
                }
                pairs
            }
        })
    }

    /// The files that the second has and the first has not, or not so. Trees will do for both. No content is read.
    pub(crate) async fn only_in(&self, first: &Revision, second: &Revision) -> Result<Vec<FileChange>, Failure> {
        let options = ["-r", "-z", "--raw", "--no-abbrev", "--no-renames", "--no-ext-diff", "--ignore-submodules=none", "--diff-filter=d"];
        let answer = self.command("diff-tree").options(&options).value(first).value(second).no_paths().done().await?;
        Ok(parse(&answer.stdout)?)
    }

    /// The files that differ, or only one of them.
    pub(crate) async fn changed(&self, revisions: &[Revision], only: Option<&Wanted>) -> Result<Vec<FileChange>, Failure> {
        let command = || self.command("diff").options(&["--raw", "--no-abbrev", "-z"]).options(PLAIN);
        let answer = match narrowed(command().option("--numstat").end_of_options(), revisions, only).done().await {
            // A partial clone has no content to count lines in. The files are known all the same.
            Err(failure) if failure.kind == FailureKind::ContentMissing => {
                narrowed(command().option(ONLY_EXACT_RENAMES).end_of_options(), revisions, only).done().await?
            }
            answer => answer?,
        };
        Ok(parse(&answer.stdout)?)
    }
}

/// With what is compared, and where. A renamed file is only seen as such if both names are looked at.
pub(super) fn narrowed(command: Command, revisions: &[Revision], only: Option<&Wanted>) -> Command {
    let command = revisions.iter().fold(command, Command::value).no_paths();
    only.into_iter().flat_map(|file| std::iter::once(&file.path).chain(&file.from)).fold(command, Command::path)
}

/// First `:mode mode id id letter NUL path NUL`, with a second path for a renamed or copied file; then
/// `added TAB deleted TAB path NUL`, or `added TAB deleted TAB NUL path NUL path NUL`.
pub(super) fn parse(answer: &[u8]) -> Result<Vec<FileChange>, Malformed> {
    let Some(answer) = answer.strip_suffix(b"\0") else {
        return if answer.is_empty() { Ok(Vec::new()) } else { Err(Malformed("a list of changes was cut off")) };
    };
    let mut parts = answer.split(|&byte| byte == 0);
    let mut files: Vec<FileChange> = Vec::new();
    let mut lines = HashMap::new();
    while let Some(part) = parts.next() {
        let mut path = || parts.next().ok_or(Malformed("a change without its path"));
        if let Some(raw) = part.strip_prefix(b":") {
            let fields: Vec<_> = raw.split(|&byte| byte == b' ').collect();
            let [old_mode, new_mode, old, new, letter] = fields[..] else { return Err(Malformed("a change")) };
            let kind = kind(letter)?;
            let first = name(path()?)?;
            let (path, from) =
                if matches!(kind, ChangeKind::Renamed | ChangeKind::Copied) { (name(path()?)?, Some(first)) } else { (first, None) };
            let modes = (bytes::mode(old_mode), bytes::mode(new_mode));
            let file = FileChange { path, from, kind, modes, old: bytes::id(old), new: bytes::id(new), lines: None };
            // Git says of a conflict that there is one and may give the difference to the working tree right after it.
            match files.last_mut().filter(|last| last.path == file.path && last.kind == ChangeKind::Conflicted) {
                Some(last) => *last = FileChange { kind: ChangeKind::Conflicted, ..file },
                None => files.push(file),
            }
        } else {
            let mut fields = part.splitn(3, |&byte| byte == b'\t');
            let (Some(added), Some(deleted), Some(place)) = (fields.next(), fields.next(), fields.next()) else {
                return Err(Malformed("the number of lines"));
            };
            let place = if place.is_empty() {
                path()?;
                path()?
            } else {
                place
            };
            if added != b"-" || deleted != b"-" {
                let number = |text| bytes::number::<u32>(text).ok_or(Malformed("the number of lines"));
                lines.insert(place, (number(added)?, number(deleted)?));
            }
        }
    }
    for file in &mut files {
        file.lines = lines.get(file.path.as_bytes()).copied();
    }
    Ok(files)
}

fn name(bytes: &[u8]) -> Result<RepoPath, Malformed> {
    RepoPath::new(bytes).map_err(|_| Malformed("the path of a change"))
}

/// A letter; behind `R` and `C` stands how much is the same.
fn kind(letter: &[u8]) -> Result<ChangeKind, Malformed> {
    Ok(match letter.first() {
        Some(b'A') => ChangeKind::Added,
        Some(b'C') => ChangeKind::Copied,
        Some(b'D') => ChangeKind::Deleted,
        Some(b'M') => ChangeKind::Modified,
        Some(b'R') => ChangeKind::Renamed,
        Some(b'T') => ChangeKind::TypeChanged,
        Some(b'U') => ChangeKind::Conflicted,
        _ => return Err(Malformed("the letter of a change")),
    })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const ID: &str = "7c41e9a0b1c2d3e4f5061728394a5b6c7d8e9f00";

    fn read(text: &str) -> Result<Vec<FileChange>, Malformed> {
        parse(text.replace("ID", ID).replace("NONE", &"0".repeat(40)).as_bytes())
    }

    #[test]
    fn files_and_their_lines_come_together() {
        let files = read(
            ":100644 100644 ID NONE M\0a\0:100644 100755 ID ID R090\0sp ace\0new\nline\0:000000 100644 NONE ID A\0pic\0\
             1\t2\ta\x003\t0\t\0sp ace\0new\nline\0-\t-\tpic\0",
        )
        .unwrap();
        assert_eq!(files.iter().map(|file| file.lines).collect::<Vec<_>>(), [Some((1, 2)), Some((3, 0)), None]);
        assert_eq!((files[0].old.is_some(), files[0].new.is_some()), (true, false));
        assert_eq!(files[1].path.as_bytes(), b"new\nline");
        assert_eq!(files[1].from.as_ref().unwrap().as_bytes(), b"sp ace");
        assert_eq!(files[1].modes, (Some(0o100_644), Some(0o100_755)));
        assert_eq!((files[2].kind, files[2].modes.0), (ChangeKind::Added, None));
    }

    #[test]
    fn a_conflict_stays_one() {
        let files = read(":000000 000000 NONE NONE U\0a\0:100644 100644 ID NONE M\0a\x001\t0\ta\0").unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!((files[0].kind, files[0].lines, files[0].old.is_some()), (ChangeKind::Conflicted, Some((1, 0)), true));
    }

    #[test]
    fn half_an_answer_is_refused() {
        assert_eq!(read("").unwrap(), []);
        for text in [
            ":100644 100644 ID ID M\0a",
            ":100644 100644 ID ID M\0",
            ":100644 ID M\0a\0",
            ":100644 100644 ID ID R100\0a\0",
            ":100644 100644 ID ID M\0/a\0",
            "1\t2\0",
            "x\t2\ta\0",
            "1\t2\t\0a\0",
        ] {
            assert!(read(text).is_err(), "{text:?}");
        }
    }

    proptest! {
        #[test]
        fn nothing_breaks_it(bytes in proptest::collection::vec(any::<u8>(), 0..80), text in "((:[0-7]{6} [0-7]{6} ID ID [ACDMRTU]|[0-9-]{1,3}\t[0-9-]{1,3}\t[a-z]?|[a-z/.]{1,3})\\x00){0,6}") {
            let _ = (parse(&bytes), read(&text));
        }
    }
}
