//! What has changed in a working tree.

use crate::{Head, Operation, RepoPath, Upstream};

/// What happened to a file since the last commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChangeKind {
    /// Its content or its mode.
    Modified,
    /// It is new.
    Added,
    /// It is gone.
    Deleted,
    /// It has another name.
    Renamed,
    /// It is a copy of another one.
    Copied,
    /// It became something else: a link, a file, a submodule.
    TypeChanged,
    /// Two sides changed it and Git could not join them.
    Conflicted,
}

/// What one side of a conflict did to the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConflictSide {
    /// Changed it.
    Modified,
    /// Added it.
    Added,
    /// Deleted it.
    Deleted,
}

/// A conflict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Conflict {
    /// What the branch that is checked out did.
    pub ours: ConflictSide,
    /// What the other one did.
    pub theirs: ConflictSide,
    /// How many places still have marks. None if the file has no lines (binary, deleted), so a side has to be taken.
    pub marks: Option<u32>,
}

/// What differs in a submodule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[allow(clippy::struct_excessive_bools, reason = "Git gives exactly these three marks")]
pub struct SubmoduleState {
    /// Another commit is checked out in it.
    pub commit: bool,
    /// Files in it have changes.
    pub changes: bool,
    /// Files in it are new.
    pub untracked: bool,
}

/// Whether Git knows the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tracking {
    /// It does.
    Tracked,
    /// It is new and nobody added it.
    Untracked,
}

/// A changed file: everything since the last commit, whether it was staged in a terminal or not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// The file.
    pub path: RepoPath,
    /// Its name before, if it was renamed or copied.
    pub from: Option<RepoPath>,
    /// What happened.
    pub kind: ChangeKind,
    /// Whether Git knows it.
    pub tracking: Tracking,
    /// The conflict, if `kind` is that.
    pub conflict: Option<Conflict>,
    /// Set for a submodule.
    pub submodule: Option<SubmoduleState>,
    /// Whether something of it stands in the index.
    pub staged: bool,
}

/// All of it at one moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    /// What is checked out.
    pub head: Head,
    /// What the branch follows.
    pub upstream: Option<Upstream>,
    /// The changed files, in the order of their paths.
    pub changes: Vec<Change>,
    /// More files changed than are listed: how many there are.
    pub cut_off: Option<usize>,
    /// What waits for the user.
    pub operation: Option<Operation>,
}

impl Status {
    /// Whether anything is changed.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.changes.is_empty()
    }

    /// The files somebody has to look at before a merge can go on.
    pub fn conflicts(&self) -> impl Iterator<Item = &Change> {
        self.changes.iter().filter(|change| change.kind == ChangeKind::Conflicted)
    }
}
