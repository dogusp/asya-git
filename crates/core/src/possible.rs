//! What makes sense now: for the menus, their keys and every button that does the same (docs/DESIGN.md §9).

use asya_for_git_model::{Capabilities, Capability, Head, OperationKind, Status};

use crate::{RemoteButton, branches::Branches};

/// A command of the menus whose sense depends on how the repository stands. Those that are not here need nothing but an open repository, or not even that.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    /// Push; of a branch that the remote does not have: publish it.
    Push,
    /// Pull.
    Pull,
    /// Fetch.
    Fetch,
    /// Open its page at the service.
    ViewAtService,
    /// Write an issue at the service.
    CreateIssue,
    /// Make a worktree.
    NewWorktree,
    /// Make a branch.
    NewBranch,
    /// Rename the branch that is checked out.
    RenameBranch,
    /// Delete the branch that is checked out.
    DeleteBranch,
    /// Discard all changes.
    DiscardAll,
    /// Put all changes aside.
    StashAll,
    /// Show what is put aside for this branch.
    StashedChanges,
    /// Merge the default branch into this one.
    UpdateFromDefault,
    /// Compare with another branch.
    CompareToBranch,
    /// Merge another branch into this one.
    Merge,
    /// The same as one commit.
    SquashAndMerge,
    /// Rebase this branch.
    Rebase,
    /// Compare with the default branch at the service.
    CompareAtService,
    /// Open the page of the branch at the service.
    BranchAtService,
    /// Look at what a pull request would have in it.
    PreviewPullRequest,
    /// Show the pull request of this branch or begin one. A branch that the remote does not have yet is published first.
    PullRequest,
    /// Rename, join, or put in another order the commits of this branch. That a merge can't be made again is a matter of the commits themselves. With changes in files it is
    /// possible, as the user's configuration can let Git put them aside; if it does not, the answer is `WouldOverwrite`.
    RewriteCommits,
    /// Move the branch to another commit.
    ResetToCommit,
}

impl Action {
    /// Those of History, which stand in no menu of the window.
    pub const OF_HISTORY: [Self; 2] = [Self::RewriteCommits, Self::ResetToCommit];
    /// All of the menus.
    pub const ALL: [Self; 21] = [
        Self::Push,
        Self::Pull,
        Self::Fetch,
        Self::ViewAtService,
        Self::CreateIssue,
        Self::NewWorktree,
        Self::NewBranch,
        Self::RenameBranch,
        Self::DeleteBranch,
        Self::DiscardAll,
        Self::StashAll,
        Self::StashedChanges,
        Self::UpdateFromDefault,
        Self::CompareToBranch,
        Self::Merge,
        Self::SquashAndMerge,
        Self::Rebase,
        Self::CompareAtService,
        Self::BranchAtService,
        Self::PreviewPullRequest,
        Self::PullRequest,
    ];
}

/// What is possible at one moment: [`Repo::possible`](crate::Repo::possible).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Possible {
    off: Vec<(Action, &'static str)>,
    /// The default branch, for "Update from **main**".
    pub default_branch: Option<String>,
}

impl Possible {
    /// Why this makes no sense now: a short sentence without a full stop, for the menu. None if it can be done.
    #[must_use]
    pub fn why_not(&self, action: Action) -> Option<&'static str> {
        self.off.iter().find(|(off, _)| *off == action).map(|(_, why)| *why)
    }

    /// Whether this can be done.
    #[must_use]
    pub fn can(&self, action: Action) -> bool {
        self.why_not(action).is_none()
    }

    pub(crate) fn new(seen: &Seen<'_>) -> Self {
        let off = Action::ALL.into_iter().chain(Action::OF_HISTORY).filter_map(|action| Some((action, seen.why_not(action)?))).collect();
        let default_branch = seen.branches.and_then(Branches::default_row).map(|row| row.name.clone());
        Self { off, default_branch }
    }
}

/// The service of its remote.
pub(crate) enum AtService {
    /// It has no remote, or that is a folder.
    Nowhere,
    /// Nobody is signed in there.
    SignedOut,
    /// Somebody is. A fork's default branch has a place to go to: where it came from.
    Here { capabilities: Capabilities, is_fork: bool },
}

/// What it is decided by. All of it is in memory.
pub(crate) struct Seen<'a> {
    pub(crate) status: Option<&'a Status>,
    pub(crate) button: Option<&'a RemoteButton>,
    pub(crate) is_running: bool,
    pub(crate) branches: Option<&'a Branches>,
    pub(crate) service: AtService,
}

const NOT_READ: &str = "The repository is being looked at";
const NO_BRANCH: &str = "No branch with commits is checked out";
const NO_COMMIT: &str = "There is no commit yet";
const NOT_THERE: &str = "The remote does not have this branch";
const IS_DEFAULT: &str = "This is the default branch";

/// What a part of the decision says: nothing in the way, or a reason.
type May = Result<(), &'static str>;

fn when(holds: bool, why: &'static str) -> May {
    if holds { Ok(()) } else { Err(why) }
}

impl Seen<'_> {
    fn why_not(&self, action: Action) -> Option<&'static str> {
        let Some(status) = self.status else { return Some(NOT_READ) };
        self.may(action, status).err()
    }

    fn may(&self, action: Action, status: &Status) -> May {
        let on_branch = || when(matches!(status.head, Head::Branch(..)), NO_BRANCH);
        let has_commit = || when(status.head.commit().is_some(), NO_COMMIT);
        let has_changes = || when(!status.is_clean(), "Nothing has changed");
        match action {
            Action::Fetch => self.remote(),
            Action::Pull => {
                self.remote()?;
                nothing_waits(status)?;
                on_branch()?;
                when(is_at_remote(status), NOT_THERE)
            }
            Action::Push => {
                self.remote()?;
                nothing_waits(status)?;
                on_branch()
            }
            Action::ViewAtService => self.service(None),
            Action::CreateIssue => self.service(Some((Capability::Issues, "This service has no issues"))),
            Action::NewWorktree => has_commit(),
            Action::NewBranch => nothing_waits(status),
            Action::RenameBranch => {
                nothing_waits(status)?;
                on_branch()
            }
            Action::DeleteBranch => {
                nothing_waits(status)?;
                on_branch()?;
                self.not_default(status)
            }
            Action::DiscardAll => {
                nothing_waits(status)?;
                has_changes()
            }
            Action::StashAll => {
                nothing_waits(status)?;
                on_branch()?;
                has_changes()
            }
            Action::StashedChanges => {
                on_branch()?;
                let stash = self.branches.ok_or(NOT_READ)?.has_stash(status.head.branch());
                when(stash, "This branch has no stashed changes")
            }
            Action::UpdateFromDefault => {
                nothing_waits(status)?;
                on_branch()?;
                self.not_default(status)?;
                self.has_default()
            }
            Action::RewriteCommits | Action::ResetToCommit => {
                nothing_waits(status)?;
                has_commit()
            }
            Action::CompareToBranch => {
                has_commit()?;
                self.has_another()
            }
            Action::Merge | Action::SquashAndMerge | Action::Rebase => {
                nothing_waits(status)?;
                on_branch()?;
                self.has_another()
            }
            Action::BranchAtService => {
                self.service(None)?;
                on_branch()?;
                when(is_at_remote(status), NOT_THERE)
            }
            Action::CompareAtService => {
                self.service(None)?;
                on_branch()?;
                self.not_default(status)?;
                self.has_default()?;
                when(is_at_remote(status), NOT_THERE)
            }
            Action::PreviewPullRequest => {
                on_branch()?;
                self.not_default(status)?;
                self.has_default()
            }
            Action::PullRequest => {
                self.service(Some((Capability::PullRequests, "This service has no pull requests")))?;
                on_branch()?;
                if matches!(self.service, AtService::Here { is_fork: true, .. }) { Ok(()) } else { self.not_default(status) }
            }
        }
    }

    /// One thing at a time goes to a remote or comes from it.
    fn remote(&self) -> May {
        when(!self.is_running, "Something is running")?;
        when(self.button.is_some_and(|button| *button != RemoteButton::PublishRepository), "This repository has no remote")
    }

    fn service(&self, needs: Option<(Capability, &'static str)>) -> May {
        match &self.service {
            AtService::Nowhere => Err("This repository is at no service"),
            AtService::SignedOut => Err("Nobody is signed in at its service"),
            AtService::Here { capabilities, .. } => needs.map_or(Ok(()), |(capability, why)| when(capabilities.has(capability), why)),
        }
    }

    fn not_default(&self, status: &Status) -> May {
        let default = self.branches.ok_or(NOT_READ)?.default_row();
        when(default.is_none_or(|row| row.local.as_ref() != status.head.branch()), IS_DEFAULT)
    }

    fn has_default(&self) -> May {
        when(self.branches.ok_or(NOT_READ)?.default_row().is_some(), "No default branch is known")
    }

    fn has_another(&self) -> May {
        when(self.branches.ok_or(NOT_READ)?.has_another(), "There is no other branch")
    }
}

/// The branch that it follows was there at the last fetch.
fn is_at_remote(status: &Status) -> bool {
    status.upstream.as_ref().is_some_and(|upstream| upstream.exists)
}

/// A search for the commit that broke something stands in nobody's way.
fn nothing_waits(status: &Status) -> May {
    match status.operation.as_ref().map(|operation| operation.kind) {
        None | Some(OperationKind::Bisect) => Ok(()),
        Some(OperationKind::Merge | OperationKind::Squash) => Err("Finish the merge first"),
        Some(OperationKind::Rebase) => Err("Finish the rebase first"),
        Some(OperationKind::CherryPick) => Err("Finish the cherry-pick first"),
        Some(OperationKind::Revert) => Err("Finish reverting first"),
        Some(OperationKind::ApplyMail) => Err("Finish applying the patches first"),
    }
}

#[cfg(test)]
mod tests {
    use asya_for_git_model::{BranchName, Change, ChangeKind, ObjectId, Operation, RemoteName, RepoPath, Tracking, Upstream};

    use super::*;
    use crate::branches::tests::branches;

    fn status(branch: &str) -> Status {
        let name = BranchName::new(branch).unwrap();
        Status {
            head: Head::Branch(name.clone(), ObjectId::parse(&"a".repeat(40)).unwrap()),
            upstream: Some(Upstream { remote: RemoteName::origin(), branch: name, exists: true, ahead: 0, behind: 0 }),
            changes: Vec::new(),
            cut_off: None,
            operation: None,
        }
    }

    fn service(is_fork: bool) -> AtService {
        AtService::Here { capabilities: Capabilities::new([Capability::PullRequests]), is_fork }
    }

    fn at(status: Option<&Status>, service: AtService) -> Possible {
        let button = status.map(|status| RemoteButton::new(status, Some(&RemoteName::origin()), false));
        Possible::new(&Seen { status, button: button.as_ref(), is_running: false, branches: Some(&branches()), service })
    }

    #[test]
    fn a_quiet_branch_can_do_all_but_what_needs_changes() {
        let possible = at(Some(&status("bow")), service(false));
        let off: Vec<_> = Action::ALL.into_iter().filter(|action| !possible.can(*action)).collect();
        assert_eq!(off, [Action::CreateIssue, Action::DiscardAll, Action::StashAll, Action::StashedChanges]);
        assert_eq!(possible.default_branch.as_deref(), Some("trunk"));
        // Another one has a stash.
        assert!(at(Some(&status("mast")), service(false)).can(Action::StashedChanges));
    }

    #[test]
    fn nothing_is_possible_before_it_was_read() {
        let possible = at(None, service(false));
        assert!(Action::ALL.into_iter().chain(Action::OF_HISTORY).all(|action| possible.why_not(action) == Some(NOT_READ)));
    }

    #[test]
    fn the_default_branch_stays_and_goes_nowhere_but_from_a_fork() {
        let possible = |is_fork| at(Some(&status("trunk")), service(is_fork));
        for action in [Action::DeleteBranch, Action::UpdateFromDefault, Action::PreviewPullRequest, Action::PullRequest] {
            assert_eq!(possible(false).why_not(action), Some(IS_DEFAULT), "{action:?}");
        }
        assert!(possible(true).can(Action::PullRequest) && possible(false).can(Action::RenameBranch));
    }

    #[test]
    fn what_waits_is_finished_first() {
        let mut status = status("bow");
        status.changes = vec![Change {
            path: RepoPath::new("a").unwrap(),
            from: None,
            kind: ChangeKind::Modified,
            tracking: Tracking::Tracked,
            conflict: None,
            submodule: None,
            staged: false,
        }];
        assert!(at(Some(&status), service(false)).can(Action::StashAll));
        status.operation = Some(Operation { kind: OperationKind::Merge, branch: None, other: None, before: None, step: None });
        let possible = at(Some(&status), service(false));
        for action in [Action::Push, Action::Pull, Action::NewBranch, Action::DiscardAll, Action::StashAll, Action::Merge, Action::Rebase]
            .into_iter()
            .chain(Action::OF_HISTORY)
        {
            assert_eq!(possible.why_not(action), Some("Finish the merge first"), "{action:?}");
        }
        assert!(possible.can(Action::Fetch) && possible.can(Action::ViewAtService));
    }

    #[test]
    fn a_branch_that_is_only_here_can_be_pushed_and_not_pulled() {
        let mut status = status("bow");
        status.upstream = None;
        let possible = at(Some(&status), AtService::SignedOut);
        assert!(possible.can(Action::Push));
        assert_eq!(possible.why_not(Action::Pull), Some(NOT_THERE));
        assert_eq!(possible.why_not(Action::BranchAtService), Some("Nobody is signed in at its service"));
        assert_eq!(at(Some(&status), service(false)).why_not(Action::BranchAtService), Some(NOT_THERE));
    }

    #[test]
    fn without_a_branch_or_a_commit_little_is_left() {
        let mut detached = status("bow");
        (detached.head, detached.upstream) = (Head::Detached(ObjectId::parse(&"a".repeat(40)).unwrap()), None);
        let possible = at(Some(&detached), AtService::Nowhere);
        assert_eq!(possible.why_not(Action::Push), Some(NO_BRANCH));
        assert!(
            [Action::Fetch, Action::NewBranch, Action::NewWorktree, Action::CompareToBranch]
                .into_iter()
                .chain(Action::OF_HISTORY)
                .all(|action| possible.can(action))
        );
        let mut empty = detached;
        empty.head = Head::Unborn(BranchName::new("main").unwrap());
        let possible = at(Some(&empty), AtService::Nowhere);
        assert_eq!(possible.why_not(Action::NewWorktree), Some(NO_COMMIT));
        assert_eq!(possible.why_not(Action::ResetToCommit), Some(NO_COMMIT));
        assert!(possible.can(Action::NewBranch), "the name of the branch to come");
    }

    #[test]
    fn one_thing_at_a_time_reaches_the_remote() {
        let (status, branches) = (status("bow"), branches());
        let button = RemoteButton::Fetch(RemoteName::origin());
        let seen = |is_running, button| {
            Possible::new(&Seen {
                status: Some(&status),
                button: Some(button),
                is_running,
                branches: Some(&branches),
                service: AtService::Nowhere,
            })
        };
        assert_eq!(seen(true, &button).why_not(Action::Push), Some("Something is running"));
        assert!(seen(true, &button).can(Action::NewBranch));
        assert_eq!(seen(false, &RemoteButton::PublishRepository).why_not(Action::Fetch), Some("This repository has no remote"));
    }
}
