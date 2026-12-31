//! What a diff is made of. `crates/diff` reads and changes it.

use std::ops::Range;

use crate::{ChangeKind, ObjectId, RepoPath};

/// What a line is in a diff.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LineKind {
    /// The same on both sides.
    Context,
    /// Only in the new file.
    Added,
    /// Only in the old file.
    Deleted,
}

/// How a line ends. It is part of the change: somebody may have changed nothing else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EndOfLine {
    /// `\n`
    Lf,
    /// `\r\n`
    CrLf,
    /// The file ends here without one.
    None,
}

/// The numbers of a line in both files, from 1. A side that has no such line has none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LineNumbers {
    /// In the old file.
    pub old: Option<u32>,
    /// In the new file.
    pub new: Option<u32>,
}

/// A line. Its bytes are kept as they are, since they go back to Git when only some lines are committed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    /// What it is.
    pub kind: LineKind,
    /// Its numbers.
    pub numbers: LineNumbers,
    /// Its bytes without the end.
    pub bytes: Vec<u8>,
    /// Its end.
    pub end: EndOfLine,
}

/// Lines that belong together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hunk {
    /// The first line in the old file and how many there are.
    pub old: (u32, u32),
    /// The first line in the new file and how many there are.
    pub new: (u32, u32),
    /// What Git writes after the second `@@`: often the function.
    pub heading: Vec<u8>,
    /// The lines.
    pub lines: Vec<DiffLine>,
}

/// A part of the text of a line, in bytes of what is shown.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Span {
    /// Where.
    pub range: Range<usize>,
}

/// Why the content is not shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NotShown {
    /// So many bytes that it is shown only when asked for.
    Large(u64),
    /// So many that it is not shown at all.
    TooLarge(u64),
}

/// What there is to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffContent {
    /// Text.
    Text {
        /// The changed places.
        hunks: Vec<Hunk>,
        /// Lines longer than the limit are in it and are cut when shown.
        long_lines: bool,
    },
    /// No text: the sizes before and after. A picture is recognised by whoever shows it.
    Binary {
        /// Bytes before, none for a new file.
        old: Option<u64>,
        /// Bytes after, none for a deleted one.
        new: Option<u64>,
    },
    /// Another commit in a submodule.
    Submodule {
        /// The one before.
        old: Option<ObjectId>,
        /// The one now.
        new: Option<ObjectId>,
    },
    /// Not shown.
    NotShown(NotShown),
    /// Only the name or the mode changed.
    Same,
}

/// The diff of one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileDiff {
    /// The file.
    pub path: RepoPath,
    /// Its name before.
    pub from: Option<RepoPath>,
    /// What happened.
    pub kind: ChangeKind,
    /// The modes before and after, such as `0o100644`; twice the same if it did not change, none for a side without the file. What is no ordinary file
    /// (a link is `0o120000`, a submodule `0o160000`) can only be chosen as a whole.
    pub modes: (Option<u32>, Option<u32>),
    /// What there is to show.
    pub content: DiffContent,
}

impl FileDiff {
    /// Whether single lines of it may be chosen: only of ordinary files that stay ordinary files and have changed lines. A link taken apart by lines would be destroyed.
    #[must_use]
    pub fn has_lines_to_choose(&self) -> bool {
        let ordinary = |mode: Option<u32>| mode.is_none_or(|mode| mode & 0o170_000 == 0o100_000);
        matches!(&self.content, DiffContent::Text { hunks, .. } if !hunks.is_empty())
            && !matches!(self.kind, ChangeKind::TypeChanged | ChangeKind::Conflicted)
            && ordinary(self.modes.0)
            && ordinary(self.modes.1)
    }
}

/// What of a file goes into the next commit.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Chosen {
    /// All of it.
    #[default]
    All,
    /// Nothing.
    Nothing,
    /// Some lines: for each hunk, in order, the places of the changed lines that are chosen. Made for one diff; when the file changed since, it has to be
    /// made again.
    Lines(Vec<Vec<usize>>),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_ordinary_files_have_lines_to_choose() {
        let diff = |kind, modes| FileDiff {
            path: RepoPath::new("a").unwrap(),
            from: None,
            kind,
            modes,
            content: DiffContent::Text {
                hunks: vec![Hunk { old: (1, 1), new: (1, 1), heading: Vec::new(), lines: Vec::new() }],
                long_lines: false,
            },
        };
        let file = Some(0o100_644);
        let link = Some(0o120_000);
        assert!(diff(ChangeKind::Modified, (file, Some(0o100_755))).has_lines_to_choose());
        assert!(diff(ChangeKind::Added, (None, file)).has_lines_to_choose());
        assert!(!diff(ChangeKind::Modified, (link, link)).has_lines_to_choose());
        assert!(!diff(ChangeKind::Deleted, (link, None)).has_lines_to_choose());
        assert!(!diff(ChangeKind::TypeChanged, (file, link)).has_lines_to_choose());
        assert!(!diff(ChangeKind::Conflicted, (file, file)).has_lines_to_choose());
        let same = FileDiff { content: DiffContent::Same, ..diff(ChangeKind::Modified, (file, file)) };
        assert!(!same.has_lines_to_choose());
        let empty =
            FileDiff { content: DiffContent::Text { hunks: Vec::new(), long_lines: false }, ..diff(ChangeKind::Added, (None, file)) };
        assert!(!empty.has_lines_to_choose());
    }
}
