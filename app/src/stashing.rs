//! The changes that are put aside on the branch that is checked out (docs/DESIGN.md §3, "Stashed changes"): what is said of them, bringing them back and
//! throwing them away. Stashes that were made elsewhere are shown to nobody and never touched.

use std::time::SystemTime;

use asya_for_git_core::{Command, Repo};
use asya_for_git_model::{BranchName, RepoPath, Stash, StashOrigin};

use crate::{
    commands::{CommandId, State},
    desk,
    doing::{self, ago, files},
    notices,
    questions::{self, Question},
};

/// That of this branch, the newest one.
pub(crate) fn of_branch(all: Vec<Stash>, branch: Option<&BranchName>) -> Option<Stash> {
    all.into_iter().find(|stash| matches!((&stash.origin, branch), (StashOrigin::Ours(of), Some(branch)) if of == branch))
}

/// "3 files, put aside 2 hours ago".
pub(crate) fn words(stash: &Stash, now: SystemTime) -> String {
    format!("{}, put aside {}", files(stash.files.len()), ago(now.duration_since(stash.time).unwrap_or_default()))
}

/// Why it can't come back now. Empty if it can.
pub(crate) fn in_the_way(paths: &[RepoPath]) -> String {
    match paths {
        [] => String::new(),
        [one] => format!("{one} has changes here too. Commit or discard them first, then these can come back."),
        more => format!("{} have changes here too. Commit or discard them first, then these can come back.", files(more.len())),
    }
}

/// Throws it away, after the question if the settings want it.
pub(crate) fn discard(repo: Repo, stash: &Stash) {
    let command = Command::DropStash(stash.commit.clone());
    if !desk::settings().prompts.discard_stash {
        doing::run_in(repo, command);
        return;
    }
    notices::action_begins();
    let id = repo.id();
    questions::ask(
        Question::new("Discard the stashed changes?", "They go from this branch. Right afterwards that can be taken back.")
            .about(stash.files.iter().map(ToString::to_string))
            .deleting("Discard", move || doing::run_in(repo.clone(), command.clone()))
            .with_never_again(|settings| settings.prompts.discard_stash = false)
            .of(id),
    );
}

/// The command that shows and hides them.
pub(crate) fn state(is_open: bool, is_there: bool, is_shown: bool) -> [(CommandId, State); 1] {
    let state = match (is_open, is_there) {
        (false, _) => State::off("Open a repository first"),
        (_, false) => State::off("Nothing is put aside on this branch"),
        _ if is_shown => State::on().titled("Hide stashed changes"),
        _ => State::on(),
    };
    [(CommandId::StashedChanges, state)]
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use asya_for_git_model::ObjectId;

    use super::*;

    fn stash(letter: &str, origin: StashOrigin) -> Stash {
        Stash {
            commit: ObjectId::parse(&letter.repeat(40)).unwrap(),
            origin,
            time: SystemTime::UNIX_EPOCH,
            files: vec![RepoPath::new("bow.rs").unwrap()],
        }
    }

    #[test]
    fn only_those_of_this_branch_are_shown() {
        let (main, other) = (BranchName::new("main").unwrap(), BranchName::new("longer-bow").unwrap());
        let all = || {
            vec![
                stash("a", StashOrigin::Elsewhere),
                stash("b", StashOrigin::Ours(other.clone())),
                stash("c", StashOrigin::Ours(main.clone())),
            ]
        };
        assert_eq!(of_branch(all(), Some(&main)), Some(stash("c", StashOrigin::Ours(main.clone()))));
        assert_eq!(of_branch(all(), None), None);
        assert_eq!(of_branch(vec![stash("a", StashOrigin::Elsewhere)], Some(&main)), None);
    }

    #[test]
    fn it_says_how_much_and_since_when() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(7200);
        assert_eq!(words(&stash("a", StashOrigin::Elsewhere), now), "1 file, put aside 2 hours ago");
    }

    #[test]
    fn the_files_in_the_way_are_named() {
        let paths = |names: &[&str]| names.iter().map(|name| RepoPath::new(*name).unwrap()).collect::<Vec<_>>();
        assert_eq!(in_the_way(&[]), "");
        assert!(in_the_way(&paths(&["bow.rs"])).starts_with("bow.rs has changes here too."));
        assert!(in_the_way(&paths(&["a", "b"])).starts_with("2 files have"));
    }

    #[test]
    fn the_command_is_on_only_with_something_put_aside() {
        let is_on = |open, there| state(open, there, false)[0].1.is_on();
        assert_eq!([is_on(true, true), is_on(true, false), is_on(false, false)], [true, false, false]);
    }
}
