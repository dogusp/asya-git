//! The button for the remote (docs/DESIGN.md §3): what it says, what it does, and the commands "Push", "Pull" and "Fetch".

use std::time::{Duration, SystemTime};

use asya_for_git_core::{Action, Command, Part, RemoteButton, Replaced, Repo, Running};
use asya_for_git_model::{Failure, FailureKind, OperationKind, Progress, Rules, Stage};

use crate::{
    commands::{CommandId, Handler, Table},
    desk,
    doing::{self, ago, commits},
    notices, open,
    questions::{self, Question},
    tags,
};

/// What takes no longer than this is not told of by the button: it would only flicker.
pub(crate) const QUIET: Duration = Duration::from_millis(300);

/// What the button shows.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Shown {
    /// What it does, for the page with the next steps: "fetch", "pull", "push", "push-tags", "force-push", "publish-branch", "publish-repository"; empty
    /// for nothing.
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
    /// `git` at the host of a Flatpak does not answer.
    pub(crate) is_silent: bool,
    /// How long ago the remotes were asked.
    pub(crate) fetched: Option<Duration>,
    /// They did not answer the last time.
    pub(crate) is_offline: bool,
    /// The service the branch goes to.
    pub(crate) service: Option<&'static str>,
    /// Why it will most likely refuse a forced push.
    pub(crate) doubt: Option<&'static str>,
    /// How many tags of here are not at the remote yet.
    pub(crate) new_tags: usize,
    /// How many commits they bring along that the remote does not have.
    pub(crate) commits_along: usize,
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
        Some(B::Fetch(remote)) if known.new_tags > 0 => usable(format!("Push {remote}"), only_here(known.new_tags, known.commits_along)),
        Some(B::Fetch(remote)) => usable(format!("Fetch {remote}"), asked()),
        Some(B::Pull { remote, ahead, behind }) => {
            Shown { ahead: *ahead, behind: *behind, can_force: *ahead > 0, ..usable(format!("Pull {remote}"), asked()) }
        }
        Some(B::Push { remote, ahead }) => Shown { ahead: *ahead, ..usable(format!("Push {remote}"), asked()) },
        Some(B::ForcePush { remote, ahead, behind }) => Shown {
            ahead: *ahead,
            behind: *behind,
            ..usable(format!("Force push {remote}"), known.doubt.map_or_else(asked, str::to_owned))
        },
        Some(B::PublishBranch(remote)) => {
            let to = known.service.map_or_else(|| remote.to_string(), str::to_owned);
            usable("Publish branch".into(), format!("Publish this branch to {to}"))
        }
        Some(B::PublishRepository) => usable("Publish repository".into(), "Only on this computer".into()),
        Some(B::NoBranch) => waits("Publish branch", "Cannot publish without a branch"),
        Some(B::Waiting(kind)) => waits(waiting(*kind), "Finish it or give it up first"),
    };
    let shown = Shown { kind: kind(known.button.as_ref(), known.new_tags > 0), ..shown };
    let Some(running) = &known.running else { return shown };
    let (below, part) = running.progress.as_ref().map_or((String::new(), None), |progress| (stage(progress), progress.part()));
    // It may still write, so it is waited for; the user hears why nothing moves.
    let below = if known.is_silent { "Git does not answer. It is still waited for".to_owned() } else { below };
    Shown { action: format!("{}…", running.words), below, is_running: true, is_usable: false, part: part.unwrap_or(-1.0), ..shown }
}

const fn kind(button: Option<&RemoteButton>, has_new_tags: bool) -> &'static str {
    match button {
        Some(RemoteButton::Fetch(_)) if has_new_tags => "push-tags",
        Some(RemoteButton::Fetch(_)) => "fetch",
        Some(RemoteButton::Pull { .. }) => "pull",
        Some(RemoteButton::Push { .. }) => "push",
        Some(RemoteButton::ForcePush { .. }) => "force-push",
        Some(RemoteButton::PublishBranch(_)) => "publish-branch",
        Some(RemoteButton::PublishRepository) => "publish-repository",
        Some(RemoteButton::NoBranch | RemoteButton::Waiting(_)) | None => "",
    }
}

/// A tag takes its commits along, and who presses the button has to know that.
fn only_here(tags: usize, along: usize) -> String {
    let count = if tags == 1 { "1 tag".to_owned() } else { format!("{tags} tags") };
    match (tags, along) {
        (1, 0) => format!("{count} is only here"),
        (_, 0) => format!("{count} are only here"),
        _ => format!("{count} and {} are only here", commits(along)),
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
        OperationKind::CherryPick => "Cherry-picking commits…",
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
        is_silent: repo.unanswered() > 0,
        fetched: repo.fetched().map(|at| SystemTime::now().duration_since(at.time()).unwrap_or_default()),
        is_offline,
        service: repo.account().map(|account| account.service.name()),
        doubt: repo.possible().doubt(Action::ForcePush),
        new_tags: tags::waiting(repo).len(),
        commits_along: tags::commits_along(repo),
    }
}

/// What the button does. Nothing while something runs: pressed twice it would be done twice.
pub(crate) fn press() {
    let Some(repo) = open::repo().filter(|repo| repo.running().is_none()) else { return };
    let branch = repo.branch();
    match (repo.remote_button(), branch) {
        (Some(RemoteButton::Fetch(_)), _) if has_only_tags(&repo) => tags::push(repo),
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
            Ok(replaced) => {
                let asks = desk::settings().prompts.force_push;
                // Who wants no question still hears of what will not work.
                if asks || replaced.rules.as_ref().is_some_and(Rules::refuses_forced_push) {
                    questions::ask(question(&repo, replaced, asks));
                } else {
                    doing::run_in(repo, Command::ForcePush { branch: replaced.branch, seen: replaced.seen });
                }
            }
            Err(failure) => notices::failed("The branch was not pushed. Your commits are still here.", &failure, &[]),
        }
    });
}

/// What the service told of a forced push to the branch that it calls `name`, as a sentence or two. None if nothing speaks against it.
fn against(name: &str, rules: Option<&Rules>) -> Option<String> {
    let rules = rules?;
    let refused = "so this will most likely be refused. Nothing is lost then, here or there.";
    if rules.no_force_push {
        Some(format!("The rules of {name} at the service allow no forced push, {refused}"))
    } else if rules.refuses_forced_push() {
        Some(format!("{name} is protected at the service, {refused}"))
    } else {
        rules.is_partial.then(|| format!("The service does not show you all rules of {name}, so it may refuse this."))
    }
}

/// `can_be_off`: the user may say that they want no such question again.
fn question(repo: &Repo, replaced: Replaced, can_be_off: bool) -> Question {
    let Replaced { branch, seen, commits: there, there: name, rules } = replaced;
    let text = if there.is_empty() {
        format!("{branch} at the remote becomes what it is here. No commit is lost there, as far as was last fetched.")
    } else {
        format!(
            "{} at the remote, listed here, are replaced by yours. Whoever works with {branch} has to fetch it anew.",
            commits(there.len())
        )
    };
    let text = against(&name.to_string(), rules.as_ref()).map_or_else(|| text.clone(), |against| format!("{against} {text}"));
    let lines: Vec<_> = there
        .iter()
        .map(|commit| format!("{} ({})", crate::shown::line(&commit.summary), crate::shown::line(&commit.author.person.name)))
        .collect();
    let (again, command) = (repo.clone(), Command::ForcePush { branch: branch.clone(), seen });
    let question = Question::new(format!("Force push {branch}?"), text)
        .about(lines)
        .deleting("Force push", move || doing::run_in(again.clone(), command.clone()))
        .of(open::Spot::of(repo));
    if can_be_off { question.with_never_again(|settings| settings.prompts.force_push = false) } else { question }
}

/// The commands that belong to the remote.
pub(crate) fn add_to(table: &mut Table) {
    let does: [(CommandId, fn()); 5] = [
        (CommandId::Fetch, || run_idle(|_| Some(Command::Fetch(None)))),
        (CommandId::UpdateSubmodules, || run_idle(|_| Some(Command::UpdateSubmodules))),
        (CommandId::GetLargeFiles, || run_idle(|_| Some(Command::PullLargeFiles))),
        (CommandId::Pull, || run_idle(|_| Some(Command::Pull(None)))),
        (CommandId::Push, push_all),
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

/// Nothing but new tags is to be sent. With a branch they go along: [`tags::after`].
fn has_only_tags(repo: &Repo) -> bool {
    matches!(repo.remote_button(), Some(RemoteButton::Fetch(_))) && !tags::waiting(repo).is_empty()
}

fn push_all() {
    match open::repo().filter(|repo| repo.running().is_none()) {
        Some(repo) if has_only_tags(&repo) => tags::push(repo),
        _ => run_idle(push),
    }
}

/// "Push" of a branch that the remote does not have publishes it, as the button does.
pub(crate) fn push(repo: &Repo) -> Option<Command> {
    let branch = repo.branch()?;
    Some(match repo.remote_button()? {
        RemoteButton::PublishBranch(remote) => Command::Publish(remote, branch),
        _ => Command::Push { branch, without_hooks: false },
    })
}

/// Whether this news says that the remotes don't answer.
pub(crate) fn is_offline(failure: &Failure) -> bool {
    failure.kind == FailureKind::Offline
}

/// Whether the button may look different after this part changed.
pub(crate) const fn concerns(part: Part) -> bool {
    matches!(part, Part::Status | Part::Refs | Part::Settings | Part::Service)
}

#[cfg(test)]
mod tests {
    use asya_for_git_model::RemoteName;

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
        assert_eq!((waits.0.as_str(), waits.1.as_str(), waits.4), ("Merging…", "Finish it or give it up first", false));
    }

    #[test]
    fn tags_that_are_only_here_are_offered_while_nothing_else_is_to_be_sent() {
        let of = |button, new_tags| {
            let shown = shown(&Known { button: Some(button), new_tags, ..Known::default() });
            (shown.kind, shown.action, shown.below, shown.is_usable)
        };
        let only_here_with = |new_tags, commits_along| {
            shown(&Known { button: Some(RemoteButton::Fetch(origin())), new_tags, commits_along, ..Known::default() }).below
        };
        let only_here = |below: &str| ("push-tags", "Push origin".to_owned(), below.to_owned(), true);
        assert_eq!(of(RemoteButton::Fetch(origin()), 1), only_here("1 tag is only here"));
        assert_eq!(of(RemoteButton::Fetch(origin()), 3), only_here("3 tags are only here"));
        assert_eq!(
            [only_here_with(1, 1), only_here_with(2, 3)],
            ["1 tag and 1 commit are only here", "2 tags and 3 commits are only here"]
        );
        assert_eq!(of(RemoteButton::Fetch(origin()), 0).0, "fetch");
        // They go along with these.
        assert_eq!(of(RemoteButton::Push { remote: origin(), ahead: 1 }, 1), of(RemoteButton::Push { remote: origin(), ahead: 1 }, 0));
        assert_eq!(of(RemoteButton::PublishBranch(origin()), 1).0, "publish-branch");
    }

    #[test]
    fn a_forced_push_is_offered_beside_a_pull_only_with_commits_to_send() {
        assert!(of(RemoteButton::Pull { remote: origin(), ahead: 1, behind: 2 }).can_force);
        assert!(!of(RemoteButton::Pull { remote: origin(), ahead: 0, behind: 2 }).can_force);
    }

    #[test]
    fn a_forced_push_that_will_be_refused_is_told_of_before() {
        let button = || Some(RemoteButton::ForcePush { remote: origin(), ahead: 1, behind: 1 });
        let of = |doubt| shown(&Known { button: button(), doubt, ..Known::default() });
        let doubted = of(Some("This branch takes no forced push at its service"));
        assert_eq!((doubted.below.as_str(), doubted.is_usable), ("This branch takes no forced push at its service", true));
        assert_eq!(of(None).below, "Not fetched yet");

        let told = |rules: Rules| against("main", Some(&rules)).unwrap_or_default();
        assert_eq!((against("main", None), told(Rules::default())), (None, String::new()));
        assert!(
            told(Rules { no_force_push: true, is_partial: true, ..Rules::default() }).contains("main at the service allow no forced push")
        );
        assert!(told(Rules { protected: true, ..Rules::default() }).starts_with("main is protected"));
        assert!(told(Rules { is_partial: true, ..Rules::default() }).contains("may refuse"));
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
        assert_eq!(last(Some(Duration::from_hours(24)), true), "Offline · last fetched 1 day ago");
        assert_eq!([last(None, false), last(None, true)], ["Not fetched yet", "Offline"]);
    }
}
