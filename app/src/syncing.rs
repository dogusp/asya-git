//! The button for the remote (docs/DESIGN.md §3): what it says, what it does, and the commands "Push", "Pull" and "Fetch".

use std::time::{Duration, SystemTime};

use asya_for_git_core::{Command, Part, RemoteButton, Replaced, Repo, Running};
use asya_for_git_model::{Failure, FailureKind, Head, OperationKind, Progress, Stage, Status};

use crate::{
    commands::{CommandId, Handler, State, Table},
    desk,
    doing::{self, ago, commits},
    notices, open,
    questions::{self, Question},
};

/// What takes no longer than this is not told of by the button: it would only flicker.
pub(crate) const QUIET: Duration = Duration::from_millis(300);

/// What the button shows.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Shown {
    /// What it does, for the page with the next steps: "fetch", "pull", "push", "force-push", "publish-branch", "publish-repository"; empty for nothing.
    pub(crate) kind: &'static str,
    pub(crate) action: String,
    pub(crate) below: String,
    pub(crate) ahead: u32,
    pub(crate) behind: u32,
    pub(crate) is_usable: bool,
    pub(crate) is_running: bool,
    /// From 0 to 1, or -1 if nobody knows.
    pub(crate) part: f64,
    /// A forced push is possible, and is not what the button itself does.
    pub(crate) can_force: bool,
}

/// What is known when it is drawn.
#[derive(Default)]
pub(crate) struct Known {
    pub(crate) button: Option<RemoteButton>,
    /// What runs, if it has run for longer than [`QUIET`].
    pub(crate) running: Option<Running>,
    /// How long ago the remotes were asked.
    pub(crate) fetched: Option<Duration>,
    /// They did not answer the last time.
    pub(crate) is_offline: bool,
    /// The service the branch goes to.
    pub(crate) service: Option<&'static str>,
}

/// For no repository.
pub(crate) fn nothing() -> Shown {
    Shown { action: "Fetch".into(), below: "No repository is open".into(), part: -1.0, ..Shown::default() }
}

/// For the repository that is open.
pub(crate) fn shown(known: &Known) -> Shown {
    use RemoteButton as B;
    let asked = || last(known.fetched, known.is_offline);
    let usable = |action: String, below: String| Shown { action, below, is_usable: true, part: -1.0, ..Shown::default() };
    let waits = |action: &str, below: &str| Shown { action: action.into(), below: below.into(), part: -1.0, ..Shown::default() };
    let shown = match &known.button {
        None => waits("Fetch", "Looking at the repository…"),
        Some(B::Fetch(remote)) => usable(format!("Fetch {remote}"), asked()),
        Some(B::Pull { remote, ahead, behind }) => {
            Shown { ahead: *ahead, behind: *behind, can_force: *ahead > 0, ..usable(format!("Pull {remote}"), asked()) }
        }
        Some(B::Push { remote, ahead }) => Shown { ahead: *ahead, ..usable(format!("Push {remote}"), asked()) },
        Some(B::ForcePush { remote, ahead, behind }) => {
            Shown { ahead: *ahead, behind: *behind, ..usable(format!("Force push {remote}"), asked()) }
        }
        Some(B::PublishBranch(remote)) => {
            let to = known.service.map_or_else(|| remote.to_string(), str::to_owned);
            usable("Publish branch".into(), format!("Publish this branch to {to}"))
        }
        Some(B::PublishRepository) => usable("Publish repository".into(), "Only on this computer".into()),
        Some(B::NoBranch) => waits("Publish branch", "Cannot publish without a branch"),
        Some(B::Waiting(kind)) => waits(waiting(*kind), "Solve the conflicts first"),
    };
    let shown = Shown { kind: kind(known.button.as_ref()), ..shown };
    let Some(running) = &known.running else { return shown };
    let (below, part) = running.progress.as_ref().map_or((String::new(), None), |progress| (stage(progress), progress.part()));
    Shown { action: format!("{}…", running.words), below, is_running: true, is_usable: false, part: part.unwrap_or(-1.0), ..shown }
}

const fn kind(button: Option<&RemoteButton>) -> &'static str {
    match button {
        Some(RemoteButton::Fetch(_)) => "fetch",
        Some(RemoteButton::Pull { .. }) => "pull",
        Some(RemoteButton::Push { .. }) => "push",
        Some(RemoteButton::ForcePush { .. }) => "force-push",
        Some(RemoteButton::PublishBranch(_)) => "publish-branch",
        Some(RemoteButton::PublishRepository) => "publish-repository",
        Some(RemoteButton::NoBranch | RemoteButton::Waiting(_)) | None => "",
    }
}

fn last(fetched: Option<Duration>, is_offline: bool) -> String {
    match (fetched.map(ago), is_offline) {
        (Some(ago), false) => format!("Last fetched {ago}"),
        (Some(ago), true) => format!("Offline · last fetched {ago}"),
        (None, false) => "Not fetched yet".into(),
        (None, true) => "Offline".into(),
    }
}

const fn waiting(kind: OperationKind) -> &'static str {
    match kind {
        OperationKind::Merge | OperationKind::Squash => "Merging…",
        OperationKind::Rebase => "Rebasing…",
        OperationKind::CherryPick => "Copying commits…",
        OperationKind::Revert => "Reverting…",
        OperationKind::Bisect => "Searching…",
        OperationKind::ApplyMail => "Applying patches…",
    }
}

/// How far it is, in words: "Sending, 30 of 120".
fn stage(progress: &Progress) -> String {
    let words = match progress.stage {
        Stage::Counting => "Counting",
        Stage::Compressing => "Compressing",
        Stage::Receiving => "Receiving",
        Stage::Sending => "Sending",
        Stage::Resolving => "Putting it together",
        Stage::CheckingOut => "Writing files",
        Stage::LargeFiles => "Large files",
        Stage::Hook => "A hook is running",
        Stage::Replaying => "Making commits again",
        Stage::Working => "Working",
    };
    match progress.count {
        Some((done, all)) if all > 0 => format!("{words}, {done} of {all}"),
        _ => words.to_owned(),
    }
}

/// What is known now of this repository. `is_told`: what runs has run long enough to be told.
pub(crate) fn known(repo: &Repo, is_told: bool, is_offline: bool) -> Known {
    Known {
        button: repo.remote_button(),
        running: repo.running().filter(|_| is_told),
        fetched: repo.fetched().map(|at| SystemTime::now().duration_since(at.time()).unwrap_or_default()),
        is_offline,
        service: repo.account().map(|account| account.service.name()),
    }
}

/// What the button does. Nothing while something runs: pressed twice it would be done twice.
pub(crate) fn press() {
    let Some(repo) = open::repo().filter(|repo| repo.running().is_none()) else { return };
    let branch = repo.branch();
    match (repo.remote_button(), branch) {
        (Some(RemoteButton::Fetch(_)), _) => doing::run_in(repo, Command::Fetch(None)),
        (Some(RemoteButton::Pull { .. }), _) => doing::run_in(repo, Command::Pull(None)),
        (Some(RemoteButton::Push { .. }), Some(branch)) => doing::run_in(repo, Command::Push { branch, without_hooks: false }),
        (Some(RemoteButton::ForcePush { .. }), _) => force_push(),
        (Some(RemoteButton::PublishBranch(remote)), Some(branch)) => doing::run_in(repo, Command::Publish(remote, branch)),
        (Some(RemoteButton::PublishRepository), _) => open::want("publish-repository", ""),
        _ => {}
    }
}

/// Asks what would be replaced at the remote, and then the user.
pub(crate) fn force_push() {
    let Some(repo) = open::repo().filter(|repo| repo.running().is_none()) else { return };
    notices::action_begins();
    desk::spawn(async move {
        match repo.force_push().await {
            Ok(replaced) if desk::settings().prompts.force_push => questions::ask(question(&repo, replaced)),
            Ok(Replaced { branch, seen, .. }) => doing::run_in(repo, Command::ForcePush { branch, seen }),
            Err(failure) => notices::failed("The branch was not pushed. Your commits are still here.", &failure, &[]),
        }
    });
}

fn question(repo: &Repo, replaced: Replaced) -> Question {
    let Replaced { branch, seen, commits: there } = replaced;
    let text = if there.is_empty() {
        format!("{branch} at the remote becomes what it is here. No commit is lost there, as far as was last fetched.")
    } else {
        format!(
            "{} at the remote, listed here, are replaced by yours. Whoever works with {branch} has to fetch it anew.",
            commits(there.len())
        )
    };
    let lines: Vec<_> = there.iter().map(|commit| format!("{} ({})", commit.summary, commit.author.person.name)).collect();
    let (again, command) = (repo.clone(), Command::ForcePush { branch: branch.clone(), seen });
    Question::new(format!("Force push {branch}?"), text)
        .about(lines)
        .deleting("Force push", move || doing::run_in(again.clone(), command.clone()))
        .with_never_again(|settings| settings.prompts.force_push = false)
        .of(repo.id())
}

/// The commands that belong to the remote.
pub(crate) fn add_to(table: &mut Table) {
    let does: [(CommandId, fn()); 3] = [
        (CommandId::Fetch, || run_idle(|_| Some(Command::Fetch(None)))),
        (CommandId::Pull, || run_idle(|_| Some(Command::Pull(None)))),
        (CommandId::Push, || run_idle(push)),
    ];
    for (id, what) in does {
        table.handle(id, Handler::does(what));
    }
}

fn run_idle(command: fn(&Repo) -> Option<Command>) {
    let Some(repo) = open::repo().filter(|repo| repo.running().is_none()) else { return };
    if let Some(command) = command(&repo) {
        doing::run_in(repo, command);
    }
}

/// "Push" of a branch that the remote does not have publishes it, as the button does.
fn push(repo: &Repo) -> Option<Command> {
    let branch = repo.branch()?;
    Some(match repo.remote_button()? {
        RemoteButton::PublishBranch(remote) => Command::Publish(remote, branch),
        _ => Command::Push { branch, without_hooks: false },
    })
}

/// Whether the commands make sense now: for no repository, `status` is none.
pub(crate) fn states(button: Option<&RemoteButton>, status: Option<&Status>, runs: bool) -> [(CommandId, State); 3] {
    use CommandId as C;
    let off = |why: &str| [C::Fetch, C::Pull, C::Push].map(|id| (id, State::off(why)));
    let (Some(button), Some(status)) = (button, status) else { return off("Open a repository first") };
    if runs {
        return off("Something is running");
    }
    if *button == RemoteButton::PublishRepository {
        return off("This repository has no remote");
    }
    let fetch = State::on();
    let (pull, push) = if matches!(button, RemoteButton::Waiting(_)) {
        (State::off("Solve the conflicts first"), State::off("Solve the conflicts first"))
    } else if !matches!(status.head, Head::Branch(..)) {
        (State::off("No branch with commits is checked out"), State::off("No branch with commits is checked out"))
    } else if matches!(button, RemoteButton::PublishBranch(_)) {
        (State::off("The remote does not have this branch"), State::on())
    } else {
        (State::on(), State::on())
    };
    [(C::Fetch, fetch), (C::Pull, pull), (C::Push, push)]
}

/// Whether this news says that the remotes don't answer.
pub(crate) fn is_offline(failure: &Failure) -> bool {
    failure.kind == FailureKind::Offline
}

/// Whether the button may look different after this part changed.
pub(crate) const fn concerns(part: Part) -> bool {
    matches!(part, Part::Status | Part::Settings)
}

#[cfg(test)]
mod tests {
    use asya_for_git_model::{BranchName, ObjectId, RemoteName};

    use super::*;

    fn origin() -> RemoteName {
        RemoteName::origin()
    }

    fn of(button: RemoteButton) -> Shown {
        shown(&Known { button: Some(button), fetched: Some(Duration::from_secs(240)), service: Some("GitHub"), ..Known::default() })
    }

    #[test]
    fn it_says_the_one_thing_to_do() {
        let words = |button| {
            let shown = of(button);
            (shown.action, shown.below, shown.ahead, shown.behind, shown.is_usable)
        };
        let fetched = || "Last fetched 4 minutes ago".to_owned();
        assert_eq!(words(RemoteButton::Fetch(origin())), ("Fetch origin".into(), fetched(), 0, 0, true));
        assert_eq!(words(RemoteButton::Pull { remote: origin(), ahead: 1, behind: 2 }), ("Pull origin".into(), fetched(), 1, 2, true));
        assert_eq!(words(RemoteButton::Push { remote: origin(), ahead: 3 }), ("Push origin".into(), fetched(), 3, 0, true));
        let force = RemoteButton::ForcePush { remote: origin(), ahead: 1, behind: 1 };
        assert_eq!(words(force), ("Force push origin".into(), fetched(), 1, 1, true));
        let publish = ("Publish branch".into(), "Publish this branch to GitHub".into(), 0, 0, true);
        assert_eq!(words(RemoteButton::PublishBranch(origin())), publish);
        assert_eq!(words(RemoteButton::PublishRepository).1, "Only on this computer");
        assert!(!words(RemoteButton::NoBranch).4);
        let waits = words(RemoteButton::Waiting(OperationKind::Merge));
        assert_eq!((waits.0.as_str(), waits.1.as_str(), waits.4), ("Merging…", "Solve the conflicts first", false));
    }

    #[test]
    fn a_forced_push_is_offered_beside_a_pull_only_with_commits_to_send() {
        assert!(of(RemoteButton::Pull { remote: origin(), ahead: 1, behind: 2 }).can_force);
        assert!(!of(RemoteButton::Pull { remote: origin(), ahead: 0, behind: 2 }).can_force);
    }

    #[test]
    fn what_runs_stands_in_the_button_with_how_far_it_is() {
        let progress = Progress { stage: Stage::Sending, count: Some((30, 120)), bytes: None };
        let running = Some(Running { words: "Pushing".into(), progress: Some(progress) });
        let shown = shown(&Known { button: Some(RemoteButton::Push { remote: origin(), ahead: 3 }), running, ..Known::default() });
        assert_eq!((shown.action.as_str(), shown.below.as_str()), ("Pushing…", "Sending, 30 of 120"));
        assert!(shown.is_running && !shown.is_usable && (shown.part - 0.25).abs() < f64::EPSILON);
    }

    #[test]
    fn offline_is_said_by_the_button() {
        assert_eq!(last(Some(Duration::from_secs(86_400)), true), "Offline · last fetched 1 day ago");
        assert_eq!([last(None, false), last(None, true)], ["Not fetched yet", "Offline"]);
    }

    #[test]
    fn commands_say_why_they_are_off() {
        let head = Head::Branch(BranchName::new("main").unwrap(), ObjectId::parse(&"a".repeat(40)).unwrap());
        let status = Status { head, upstream: None, changes: Vec::new(), cut_off: None, operation: None };
        let on = |button: &RemoteButton, runs| states(Some(button), Some(&status), runs).map(|(_, state)| state.is_on());
        assert_eq!(on(&RemoteButton::Push { remote: origin(), ahead: 1 }, false), [true, true, true]);
        assert_eq!(on(&RemoteButton::PublishBranch(origin()), false), [true, false, true], "pushing it publishes it");
        assert_eq!(on(&RemoteButton::PublishRepository, false), [false, false, false]);
        assert_eq!(on(&RemoteButton::Fetch(origin()), true), [false, false, false]);
        assert!(states(None, None, false).iter().all(|(_, state)| !state.is_on()));
    }
}
