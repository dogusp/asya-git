//! The plain types every other crate of Asya for Git speaks in. Nothing here reads a file, starts a program or reaches a network.
//!
//! What comes from outside (names, ids, addresses) has a type that can only be made by checking it, so that an unchecked string never becomes
//! an argument of `git` (docs/ARCHITECTURE.md §5).

mod bytes;
mod change;
mod commit;
mod diff;
mod failure;
mod id;
mod name;
mod path;
mod progress;
mod remote;
mod repository;
mod service;

pub use bytes::{NotOnThisSystem, is_hidden};
pub use change::{Change, ChangeKind, Conflict, ConflictSide, Status, SubmoduleState, Tracking};
pub use commit::{Commit, CommitText, Person, Signature, SignatureState};
pub use diff::{Chosen, DiffContent, DiffLine, EndOfLine, FileDiff, Hunk, LineKind, LineNumbers, NotShown, Span};
pub use failure::{Failure, FailureKind, WayOut};
pub use id::{ObjectId, ObjectIdError};
pub use name::{BranchName, NameError, RefName, RemoteName, Revision, TagName};
pub use path::{PathError, RepoPath};
pub use progress::{Progress, Stage};
pub use remote::{AddressError, RemoteAddress, Transport};
pub use repository::{
    Branch, Head, Operation, OperationKind, Remote, RepositoryId, Stash, StashOrigin, Tag, Upstream, Worktree, WorktreeState,
};
pub use service::{
    Account, AccountId, Capabilities, Capability, Check, CheckState, CheckStep, Comment, ForkName, Host, HostError, Issue, Mention,
    NewPullRequest, NewRepository, Owner, OwnerKind, PullRequest, PullRequestState, RemoteRepository, Review, ReviewVerdict, Rules,
    ServiceKind, Visibility, Words,
};
