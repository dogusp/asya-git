//! A repository: what is checked out, its branches, worktrees, stashes, and what is going on in it.

use std::{path::PathBuf, time::SystemTime};

use serde::{Deserialize, Serialize};

use crate::{BranchName, ObjectId, RefName, RemoteAddress, RemoteName, RepoPath, TagName};

/// A repository in the list of this app. The number is ours and is never used twice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RepositoryId(pub u64);

/// What is checked out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Head {
    /// A branch and its newest commit.
    Branch(BranchName, ObjectId),
    /// A branch without a commit yet: a new repository.
    Unborn(BranchName),
    /// A commit and no branch.
    Detached(ObjectId),
}

impl Head {
    /// The branch, if there is one.
    #[must_use]
    pub fn branch(&self) -> Option<&BranchName> {
        match self {
            Self::Branch(name, _) | Self::Unborn(name) => Some(name),
            Self::Detached(_) => None,
        }
    }

    /// The commit, if there is one.
    #[must_use]
    pub fn commit(&self) -> Option<&ObjectId> {
        match self {
            Self::Branch(_, id) | Self::Detached(id) => Some(id),
            Self::Unborn(_) => None,
        }
    }
}

/// The branch at a remote that a branch follows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Upstream {
    /// Its remote.
    pub remote: RemoteName,
    /// Its name there.
    pub branch: BranchName,
    /// Whether it was there at the last fetch. A merged branch is often deleted.
    pub exists: bool,
    /// Commits here that are not there.
    pub ahead: u32,
    /// Commits there that are not here.
    pub behind: u32,
}

/// A branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Branch {
    /// Its full name: one of ours or one at a remote.
    pub reference: RefName,
    /// Its newest commit.
    pub tip: ObjectId,
    /// When that was made.
    pub committed: SystemTime,
    /// The first line of its message.
    pub summary: String,
    /// What it follows; none for a branch at a remote.
    pub upstream: Option<Upstream>,
    /// The folder of another worktree that has it out: it can't be switched to here.
    pub elsewhere: Option<PathBuf>,
}

/// A tag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    /// Its name.
    pub name: TagName,
    /// What the name stands for in Git: the commit itself, or the object that holds the message. A tag that was made again under its name has another one.
    pub id: ObjectId,
    /// The commit it stands at.
    pub commit: ObjectId,
    /// Its message, if it has one.
    pub message: Option<String>,
}

/// A remote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remote {
    /// Its name.
    pub name: RemoteName,
    /// Where it is fetched from; none if the address in the configuration is one we don't open.
    pub fetch: Option<RemoteAddress>,
    /// Where it is pushed to, if that is somewhere else.
    pub push: Option<RemoteAddress>,
}

/// Whether a worktree can be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorktreeState {
    /// It is there.
    Ready,
    /// Its folder is gone.
    Missing,
    /// Somebody locked it, with the reason if one was given.
    Locked(Option<String>),
}

/// A folder of the repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worktree {
    /// The folder.
    pub folder: PathBuf,
    /// What is checked out; none for a bare repository.
    pub head: Option<Head>,
    /// The first one, which holds the repository itself.
    pub main: bool,
    /// Whether it can be used.
    pub state: WorktreeState,
}

/// Who made a stash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StashOrigin {
    /// This app, for a branch.
    Ours(BranchName),
    /// Somebody else: shown to nobody and never touched.
    Elsewhere,
}

/// Changes put aside.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stash {
    /// Its commit, which stays the same while the numbers of stashes move.
    pub commit: ObjectId,
    /// Who made it.
    pub origin: StashOrigin,
    /// When.
    pub made: SystemTime,
    /// Its files.
    pub files: Vec<RepoPath>,
}

/// What is going on and waits for the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OperationKind {
    /// A merge.
    Merge,
    /// A merge whose result becomes one commit.
    Squash,
    /// A rebase, with a list of steps or without.
    Rebase,
    /// A cherry-pick.
    CherryPick,
    /// A revert.
    Revert,
    /// A search for the commit that broke something. Shown, not driven by us.
    Bisect,
    /// Patches from mails. Shown, not driven by us.
    ApplyMail,
}

/// An operation that stopped in the middle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Operation {
    /// Its kind.
    pub kind: OperationKind,
    /// The branch it changes, where Git says so. During a rebase no branch is checked out.
    pub branch: Option<BranchName>,
    /// What comes in.
    pub other: Option<ObjectId>,
    /// Where the branch stood before.
    pub before: Option<ObjectId>,
    /// The step it is at and how many there are, with a rebase or several commits.
    pub step: Option<(u32, u32)>,
}
