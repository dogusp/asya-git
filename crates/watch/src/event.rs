//! What is told.

use std::{
    fmt,
    ops::{BitOr, BitOrAssign},
};

/// Kinds of things that changed, one or several.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Changes(u8);

impl Changes {
    /// Nothing.
    pub const NONE: Self = Self(0);
    /// Files of the working tree that `git` does not ignore, or a submodule's commit.
    pub const WORKING_TREE: Self = Self(1);
    /// The index: something was staged, or a commit was made.
    pub const INDEX: Self = Self(1 << 1);
    /// What is checked out here, or an operation that is going on, such as a merge.
    pub const HEAD: Self = Self(1 << 2);
    /// Branches, tags, stashes, or what was fetched.
    pub const REFS: Self = Self(1 << 3);
    /// The other worktrees: one came or went, or has something else checked out.
    pub const WORKTREES: Self = Self(1 << 4);
    /// The repository's configuration or its hooks: the trust in it is to be looked at again.
    pub const CONFIGURATION: Self = Self(1 << 5);
    /// What `git` ignores may be something else now: the caller renews its answers and says so with [`Watch::rules_changed`](crate::Watch::rules_changed).
    pub const IGNORE_RULES: Self = Self(1 << 6);
    /// Everything, as nobody knows what was missed.
    pub const ALL: Self = Self((1 << 7) - 1);

    const NAMES: [(Self, &'static str); 7] = [
        (Self::WORKING_TREE, "working tree"),
        (Self::INDEX, "index"),
        (Self::HEAD, "head"),
        (Self::REFS, "refs"),
        (Self::WORKTREES, "worktrees"),
        (Self::CONFIGURATION, "configuration"),
        (Self::IGNORE_RULES, "ignore rules"),
    ];

    /// Whether all of `others` are among them.
    #[must_use]
    pub const fn contains(self, others: Self) -> bool {
        self.0 & others.0 == others.0
    }

    /// Whether there are none.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

impl BitOr for Changes {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

impl BitOrAssign for Changes {
    fn bitor_assign(&mut self, other: Self) {
        self.0 |= other.0;
    }
}

impl fmt::Debug for Changes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(Self::NAMES.into_iter().filter(|(change, _)| self.contains(*change)).map(|(_, name)| name)).finish()
    }
}

/// What a watch tells.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// These changed.
    Changed(Changes),
    /// Time to look, as the system does not tell everything here. Comes only while [`Reach`] is not [`Reach::Whole`].
    Poll,
    /// How much is watched is something else now.
    Reach(Reach),
    /// The folder of the repository is gone. Nothing comes after it.
    Gone,
}

/// How much of the repository is watched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reach {
    /// All of it.
    Whole,
    /// Not every change is told at once.
    Partly(Why),
    /// None of it: there is only [`Event::Poll`].
    Nothing(Why),
}

/// Why not everything is watched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    /// It has more folders than this app takes of the user's watches.
    TooManyFolders,
    /// The user has no watches left; other programs use them.
    SystemLimit,
    /// It is on another computer, whose own changes the system does not tell.
    Network,
    /// Anything else, in the system's words.
    System(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_add_up() {
        let mut changes = Changes::INDEX | Changes::REFS;
        assert!(changes.contains(Changes::REFS) && !changes.contains(Changes::REFS | Changes::HEAD));
        changes |= Changes::HEAD;
        assert!(changes.contains(Changes::REFS | Changes::HEAD));
        assert!(Changes::NONE.is_empty() && Changes::default() == Changes::NONE && !changes.is_empty());
    }

    #[test]
    fn all_has_every_kind() {
        let every = Changes::NAMES.into_iter().fold(Changes::NONE, |sum, (change, _)| sum | change);
        assert_eq!(every, Changes::ALL);
        assert_eq!(format!("{:?}", Changes::INDEX | Changes::HEAD), r#"{"index", "head"}"#);
    }
}
