//! The button for the remote: what it does now (docs/DESIGN.md §3).

use asya_for_git_model::{Head, OperationKind, RemoteName, Status};

/// What the last button of the toolbar does. Its words and the time below it are the interface's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteButton {
    /// Nothing to send or get.
    Fetch(RemoteName),
    /// There are commits to get, and maybe some to send.
    Pull {
        /// From where.
        remote: RemoteName,
        /// To send.
        ahead: u32,
        /// To get.
        behind: u32,
    },
    /// There are commits to send.
    Push {
        /// Where to.
        remote: RemoteName,
        /// How many.
        ahead: u32,
    },
    /// The commits at the remote were made anew here.
    ForcePush {
        /// Where to.
        remote: RemoteName,
        /// To send.
        ahead: u32,
        /// To be replaced there.
        behind: u32,
    },
    /// The remote does not have the branch.
    PublishBranch(RemoteName),
    /// There is no remote.
    PublishRepository,
    /// No branch is checked out. Disabled.
    NoBranch,
    /// This waits for the user. Disabled.
    Waiting(OperationKind),
}

impl RemoteButton {
    /// From what is known. `is_rewritten`: all commits that are only at the remote were ours and were made anew.
    pub(crate) fn new(status: &Status, remote: Option<&RemoteName>, is_rewritten: bool) -> Self {
        let Some(remote) = remote else { return Self::PublishRepository };
        if let Some(operation) = &status.operation
            && operation.kind != OperationKind::Bisect
        {
            return Self::Waiting(operation.kind);
        }
        // A branch without a commit has nothing to publish yet.
        let Head::Branch(..) = &status.head else {
            return if status.head.branch().is_some() { Self::Fetch(remote.clone()) } else { Self::NoBranch };
        };
        let Some(upstream) = status.upstream.as_ref().filter(|upstream| upstream.exists) else {
            return Self::PublishBranch(remote.clone());
        };
        let (remote, ahead, behind) = (upstream.remote.clone(), upstream.ahead, upstream.behind);
        match (ahead, behind) {
            (0, 0) => Self::Fetch(remote),
            (_, 0) => Self::Push { remote, ahead },
            (1.., _) if is_rewritten => Self::ForcePush { remote, ahead, behind },
            _ => Self::Pull { remote, ahead, behind },
        }
    }
}

#[cfg(test)]
mod tests {
    use asya_for_git_model::{BranchName, ObjectId, Operation, Upstream};

    use super::*;

    fn status(counts: Option<(u32, u32)>) -> Status {
        let branch = || BranchName::new("main").unwrap();
        Status {
            head: Head::Branch(branch(), ObjectId::parse(&"a".repeat(40)).unwrap()),
            upstream: counts.map(|(ahead, behind)| Upstream {
                remote: RemoteName::new("harbour").unwrap(),
                branch: branch(),
                exists: true,
                ahead,
                behind,
            }),
            changes: Vec::new(),
            cut_off: None,
            operation: None,
        }
    }

    #[test]
    fn every_state_has_its_button() {
        let (origin, harbour) = (RemoteName::origin(), RemoteName::new("harbour").unwrap());
        let button = |status: &Status| RemoteButton::new(status, Some(&origin), false);
        assert_eq!(RemoteButton::new(&status(None), None, false), RemoteButton::PublishRepository);
        assert_eq!(button(&status(None)), RemoteButton::PublishBranch(origin.clone()));
        assert_eq!(button(&status(Some((0, 0)))), RemoteButton::Fetch(harbour.clone()));
        assert_eq!(button(&status(Some((2, 0)))), RemoteButton::Push { remote: harbour.clone(), ahead: 2 });
        assert_eq!(button(&status(Some((0, 3)))), RemoteButton::Pull { remote: harbour.clone(), ahead: 0, behind: 3 });
        assert_eq!(button(&status(Some((2, 3)))), RemoteButton::Pull { remote: harbour.clone(), ahead: 2, behind: 3 });
        let rewritten = RemoteButton::new(&status(Some((2, 3))), Some(&origin), true);
        assert_eq!(rewritten, RemoteButton::ForcePush { remote: harbour, ahead: 2, behind: 3 });
        let mut gone = status(Some((0, 0)));
        gone.upstream.as_mut().unwrap().exists = false;
        assert_eq!(button(&gone), RemoteButton::PublishBranch(origin.clone()));
        let mut detached = status(None);
        detached.head = Head::Detached(ObjectId::parse(&"a".repeat(40)).unwrap());
        assert_eq!(button(&detached), RemoteButton::NoBranch);
    }

    #[test]
    fn what_waits_comes_first_but_a_search_does_not_stand_in_the_way() {
        let waits = |kind| {
            let mut status = status(Some((1, 0)));
            status.operation = Some(Operation { kind, branch: None, other: None, before: None, step: None });
            RemoteButton::new(&status, Some(&RemoteName::origin()), false)
        };
        assert_eq!(waits(OperationKind::Rebase), RemoteButton::Waiting(OperationKind::Rebase));
        assert!(matches!(waits(OperationKind::Bisect), RemoteButton::Push { .. }));
    }
}
