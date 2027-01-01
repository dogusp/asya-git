//! Which commands about the open repository make sense now. The core decides it, with the reason ([`Repo::possible`]); here stands only which command
//! of the menus is which of its actions.

use asya_for_git_core::{Action, Possible, Repo};

use crate::{
    at_service,
    commands::{CommandId, State},
    desk, open, stashing,
};

/// Those that the core decides.
const DECIDED: [(CommandId, Action); 21] = [
    (CommandId::Push, Action::Push),
    (CommandId::Pull, Action::Pull),
    (CommandId::Fetch, Action::Fetch),
    (CommandId::ViewAtService, Action::ViewAtService),
    (CommandId::CreateIssue, Action::CreateIssue),
    (CommandId::NewWorktree, Action::NewWorktree),
    (CommandId::NewBranch, Action::NewBranch),
    (CommandId::RenameBranch, Action::RenameBranch),
    (CommandId::DeleteBranch, Action::DeleteBranch),
    (CommandId::DiscardAll, Action::DiscardAll),
    (CommandId::StashAll, Action::StashAll),
    (CommandId::StashedChanges, Action::StashedChanges),
    (CommandId::UpdateFromDefault, Action::UpdateFromDefault),
    (CommandId::CompareToBranch, Action::CompareToBranch),
    (CommandId::Merge, Action::Merge),
    (CommandId::SquashAndMerge, Action::SquashAndMerge),
    (CommandId::Rebase, Action::Rebase),
    (CommandId::CompareAtService, Action::CompareAtService),
    (CommandId::BranchAtService, Action::BranchAtService),
    (CommandId::PreviewPullRequest, Action::PreviewPullRequest),
    (CommandId::PullRequest, Action::PullRequest),
];

/// Those that only need a repository.
const ALWAYS: [CommandId; 3] = [CommandId::Changes, CommandId::FilterChanges, CommandId::GoToSummary];

/// Tells the menus what is possible now. For every event that may change it.
pub(crate) fn look_again() {
    let possible = open::repo().as_ref().map(Repo::possible);
    let pull = open::repo().and_then(|repo| {
        let is_there = at_service::here(&repo).is_some();
        Some(at_service::title(repo.account()?.service, is_there, repo.remote_button().as_ref()))
    });
    desk::set_commands(states(possible.as_ref(), stashing::is_shown(), pull));
}

fn states(possible: Option<&Possible>, is_stash_shown: bool, pull: Option<&'static str>) -> Vec<(CommandId, State)> {
    let closed = || State::off("Open a repository first");
    let decided = DECIDED.into_iter().map(|(id, action)| {
        let state = possible.map_or_else(closed, |possible| possible.why_not(action).map_or_else(State::on, State::off));
        let state = match (id, possible.and_then(|possible| possible.default_branch.clone())) {
            (CommandId::UpdateFromDefault, Some(branch)) => state.titled("Update from").about(branch),
            (CommandId::StashedChanges, _) if is_stash_shown => state.titled("Hide stashed changes"),
            (CommandId::PullRequest, _) => match pull {
                Some(title) => state.titled(title),
                None => state,
            },
            _ => state,
        };
        (id, state)
    });
    let always = ALWAYS.into_iter().map(|id| (id, if possible.is_some() { State::on() } else { closed() }));
    decided.chain(always).collect()
}

/// Those whose state is decided here.
#[cfg(test)]
pub(crate) fn decided() -> impl Iterator<Item = CommandId> {
    DECIDED.into_iter().map(|(id, _)| id).chain(ALWAYS)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn every_action_of_the_core_has_its_command() {
        let actions: Vec<_> = DECIDED.iter().map(|(_, action)| *action).collect();
        assert_eq!(actions, Action::ALL);
        assert_eq!(DECIDED.iter().map(|(id, _)| id).collect::<HashSet<_>>().len(), DECIDED.len());
    }

    #[test]
    fn without_a_repository_nothing_of_it_can_be_done() {
        let states = states(None, false, None);
        assert_eq!(states.len(), DECIDED.len() + ALWAYS.len());
        assert!(states.iter().all(|(_, state)| !state.is_on()));
    }
}
