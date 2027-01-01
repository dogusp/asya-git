//! The box for the next commit (docs/DESIGN.md §3): what its button says and whether it can be pressed, what it warns of, and the questions before a
//! commit is made, changed or undone.

use asya_for_git_core::{ChangeFilter, ChangeRow, Command, CommitOptions, Repo, Tick};
use asya_for_git_model::{Account, ChangeKind, Commit, CommitText, OperationKind, Person, RepoPath, Rules, ServiceKind, Status, is_hidden};

use crate::{
    doing::{self, files},
    notices, open,
    questions::{self, Question},
    shown,
};

/// A summary is best no longer than this: services cut it there.
const LONG: usize = 72;

/// GitHub takes no file over this.
const GITHUB_LIMIT: u64 = 100 * 1024 * 1024;

/// What is typed and chosen in the box.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Typed {
    pub(crate) summary: String,
    pub(crate) description: String,
    /// `Name <address>`.
    pub(crate) co_authors: Vec<String>,
    /// The commit that is changed instead of making a new one.
    pub(crate) amends: Option<asya_for_git_model::ObjectId>,
    pub(crate) without_hooks: bool,
    pub(crate) sign_off: bool,
    pub(crate) empty: bool,
}

/// Whether what hooks say is about the commit of this box: a push and others have hooks as well.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Hooks {
    /// Nothing of them is shown.
    #[default]
    Silent,
    /// The commit is being made.
    Run,
    /// It was not made, and they may say why. Until the next command, which makes the core forget it.
    Refused,
}

impl Hooks {
    /// The commit is there, or not. If it was not waited for any more, nothing changes.
    pub(crate) const fn ended(self, is_done: bool) -> Self {
        match (self, is_done) {
            (Self::Run, true) => Self::Silent,
            (Self::Run, false) => Self::Refused,
            (other, _) => other,
        }
    }

    /// Whether their lines are shown. Before the commit runs the core still has what hooks said of the command before.
    pub(crate) const fn are_shown(self, runs: bool) -> bool {
        match self {
            Self::Silent => false,
            Self::Run => runs,
            Self::Refused => true,
        }
    }

    /// Something began or ended. `now` is what the core has of them, `last` what they said at the end: the user's next command made the core forget that, one
    /// in the background leaves it.
    pub(crate) fn heard(self, now: &[String], last: &[String]) -> Self {
        if self == Self::Refused && now != last { Self::Silent } else { self }
    }
}

/// What is known of the repository.
#[derive(Debug, Clone, Default)]
pub(crate) struct Known {
    /// How many files go into the commit.
    pub(crate) chosen: usize,
    /// The only one of them.
    pub(crate) only: Option<ChangeRow>,
    /// What waits in the middle, and how many conflicts are left.
    pub(crate) waits: Option<(OperationKind, usize)>,
    pub(crate) branch: Option<String>,
    pub(crate) has_commits: bool,
    /// Something writes.
    pub(crate) runs: bool,
}

/// The button.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Button {
    pub(crate) words: String,
    /// Shown in bold after them.
    pub(crate) branch: String,
    /// Why it can't be pressed. Empty if it can.
    pub(crate) reason: String,
}

/// What is known now.
pub(crate) fn known(repo: &Repo, status: &Status) -> Known {
    let changes = repo.changes(&ChangeFilter::default());
    let chosen = changes.as_ref().map_or(0, asya_for_git_core::Changes::chosen);
    let only = changes.filter(|_| chosen == 1).and_then(|changes| {
        let mut all = changes.window(0, changes.count()).into_iter();
        all.find(|change| change.tick != Tick::Nothing)
    });
    let waits = status.operation.as_ref().filter(|operation| is_ours(operation.kind));
    Known {
        chosen,
        only,
        waits: waits.map(|operation| (operation.kind, status.conflicts().count())),
        branch: status.head.branch().map(ToString::to_string),
        has_commits: status.head.commit().is_some(),
        runs: repo.running().is_some(),
    }
}

/// A search for a commit and patches from mails go on in the terminal, where they were begun; commits are made as ever meanwhile.
const fn is_ours(kind: OperationKind) -> bool {
    !matches!(kind, OperationKind::Bisect | OperationKind::ApplyMail)
}

/// "merge", for the words of the button that goes on.
pub(crate) const fn operation(kind: OperationKind) -> &'static str {
    match kind {
        OperationKind::Merge | OperationKind::Squash => "merge",
        OperationKind::Rebase => "rebase",
        OperationKind::CherryPick => "copying of commits",
        OperationKind::Revert => "revert",
        OperationKind::Bisect => "search",
        OperationKind::ApplyMail => "patches",
    }
}

/// The summary that stands in an empty field and is taken as it is: only where one file says it all.
pub(crate) fn suggested(only: Option<&ChangeRow>) -> String {
    let Some(change) = only else { return String::new() };
    let verb = match change.kind {
        ChangeKind::Added | ChangeKind::Copied => "Create",
        ChangeKind::Deleted => "Delete",
        ChangeKind::Renamed => "Rename",
        _ => "Update",
    };
    format!("{verb} {}", change.name)
}

pub(crate) fn button(known: &Known, typed: &Typed) -> Button {
    let has_summary = !typed.summary.trim().is_empty() || typed.amends.is_none() && !suggested(known.only.as_ref()).is_empty();
    if let Some((kind, conflicts)) = known.waits {
        let reason = match (known.runs, conflicts) {
            (true, _) => "Something is running".into(),
            (_, 0) => String::new(),
            (_, 1) => "1 file still has a conflict".into(),
            (_, left) => format!("{left} files still have conflicts"),
        };
        return Button { words: format!("Go on with the {}", operation(kind)), branch: String::new(), reason };
    }
    let (words, branch) = match (&typed.amends, &known.branch) {
        (Some(_), _) => ("Change the last commit".to_owned(), String::new()),
        (None, Some(branch)) if known.chosen > 0 => (format!("Commit {} to", files(known.chosen)), branch.clone()),
        (None, Some(branch)) => ("Commit to".to_owned(), branch.clone()),
        (None, None) => (format!("Commit {}", files(known.chosen)), String::new()),
    };
    let reason = if known.runs {
        "Something is running"
    } else if known.chosen == 0 && typed.amends.is_none() && !typed.empty {
        "Choose at least one file first"
    } else if !has_summary {
        "Write a summary first"
    } else {
        ""
    };
    Button { words, branch, reason: reason.into() }
}

/// What the user should know before the commit, each a sentence.
/// `says_length`: the user wants to hear of a long summary.
pub(crate) fn warnings(typed: &Typed, branch: Option<&str>, rules: Option<&Rules>, has_identity: bool, says_length: bool) -> Vec<String> {
    let mut all = Vec::new();
    let length = typed.summary.chars().count();
    if says_length && length > LONG {
        all.push(format!("The summary has {length} letters. Past {LONG} it is cut short in lists; the rest fits into the description."));
    }
    if [&typed.summary, &typed.description].into_iter().any(|text| text.chars().any(|c| is_hidden(c) && !matches!(c, '\n' | '\t'))) {
        all.push("The message has characters in it that can't be seen.".into());
    }
    if let (Some(rules), Some(branch)) = (rules, branch) {
        if rules.protected || rules.needs_pull_request {
            all.push(format!("{branch} is protected, so these commits can't be pushed to it. Make a branch for them."));
        }
        if rules.needs_signature {
            all.push(format!("{branch} takes only signed commits."));
        }
        all.extend(rules.others.iter().map(|rule| format!("A rule of {branch}: {rule}")));
    }
    if !has_identity {
        all.push("Git does not know your name and email yet. Every commit needs them.".into());
    }
    all
}

/// The sentence for an address that is none of the user's at the service: the commits would be nobody's there. Nothing is said where the service tells no
/// addresses.
pub(crate) fn unknown_address(email: &str, account: Option<&Account>) -> Option<String> {
    let account = account.filter(|account| !account.emails.is_empty())?;
    let email = email.to_lowercase();
    // GitHub's first form of the address that hides the real one; it is in no list.
    let hidden = format!("{}@users.noreply.github.com", account.login.to_lowercase());
    let is_known =
        account.emails.iter().any(|known| known.to_lowercase() == email) || account.id.service == ServiceKind::GitHub && email == hidden;
    let service = account.id.service.name();
    (!is_known).then(|| format!("{service} does not know {email} as an address of yours, so it will not show these commits as yours."))
}

/// Somebody typed as `Name <address>`. What is wrong with it, otherwise.
pub(crate) fn person(typed: &str) -> Result<Person, &'static str> {
    const FORM: &str = "Write it as Name <address>";
    let (name, rest) = typed.trim().split_once('<').ok_or(FORM)?;
    let (name, email) = (name.trim(), rest.strip_suffix('>').ok_or(FORM)?.trim());
    let is_address = email.split_once('@').is_some_and(|(user, host)| !user.is_empty() && !host.is_empty());
    if name.is_empty() || !is_address || email.contains(['<', '>', ' ']) {
        return Err(FORM);
    }
    Ok(Person { name: name.to_owned(), email: email.to_owned() })
}

/// The commit as the core takes it.
pub(crate) fn command(typed: &Typed, only: Option<&ChangeRow>) -> Command {
    let summary = if typed.summary.trim().is_empty() && typed.amends.is_none() { suggested(only) } else { typed.summary.clone() };
    let text = CommitText {
        summary,
        description: typed.description.clone(),
        co_authors: typed.co_authors.iter().filter_map(|person| self::person(person).ok()).collect(),
    };
    let Typed { amends, without_hooks, sign_off, empty, .. } = typed.clone();
    Command::Commit(text, CommitOptions { amend: amends, without_hooks, sign_off, empty })
}

/// What is asked before the last commit is changed instead of making a new one. `is_pushed`: others may have it. `writes_over`: its message takes the
/// place of one that was begun.
fn words_of_amending(is_pushed: bool, writes_over: bool) -> (&'static str, String) {
    const ASIDE: &str = "What you typed for the next commit makes room for its message, and comes back afterwards.";
    const PUSHED: &str = "It is at the remote already, and others may have it. Afterwards the branch has to be force pushed.";
    match (is_pushed, writes_over) {
        (false, _) => ("Change the last commit?", ASIDE.to_owned()),
        (true, false) => ("Change a commit that was pushed?", PUSHED.to_owned()),
        (true, true) => ("Change a commit that was pushed?", format!("{PUSHED} {ASIDE}")),
    }
}

/// The question before that. Only what is about the message can be left out the next time, never that others have the commit.
pub(crate) fn question_of_amending(is_pushed: bool, writes_over: bool, go_on: impl Fn() + Send + Sync + 'static) -> Question {
    let (title, text) = words_of_amending(is_pushed, writes_over);
    let question = Question::new(title, text).way("Change it", go_on);
    if is_pushed { question } else { question.with_never_again(|settings| settings.prompts.replace_message = false) }
}

/// A question before the commit, if there is a reason for one. `hidden`: how many chosen files the filter hides.
pub(crate) fn question_of_hidden(hidden: usize, go_on: impl Fn() + Send + Sync + 'static) -> Question {
    let what = if hidden == 1 { "1 file that the filter hides".to_owned() } else { format!("{hidden} files that the filter hides") };
    Question::new(format!("Commit {what} as well?"), "It is included, but not in the list as you see it now.")
        .way("Commit all", go_on)
        .with_never_again(|settings| settings.prompts.commit_hidden_files = false)
}

/// The chosen files that the service would refuse for their size. It looks at the disk: not on Qt's thread.
pub(crate) fn too_large(repo: &Repo) -> Vec<RepoPath> {
    if repo.account().is_none_or(|account| account.service != ServiceKind::GitHub) {
        return Vec::new();
    }
    let Some(changes) = repo.changes(&ChangeFilter::default()) else { return Vec::new() };
    let is_large = |change: &ChangeRow| {
        let size = repo.path_of(&change.path).and_then(|path| std::fs::symlink_metadata(path).ok()).map_or(0, |file| file.len());
        change.tick != Tick::Nothing && size > GITHUB_LIMIT
    };
    changes.window(0, changes.count()).into_iter().filter(is_large).map(|change| change.path).collect()
}

pub(crate) fn question_of_large(large: &[RepoPath], go_on: impl Fn() + Send + Sync + 'static) -> Question {
    let text = "GitHub refuses files over 100 MB, so a push with them would fail. If Git LFS keeps them, all is well.";
    Question::new(format!("Commit {} over 100 MB?", files(large.len())), text)
        .about(large.iter().map(ToString::to_string))
        .way("Commit anyway", go_on)
}

/// Undoes the newest commit, which the user sees under the box.
pub(crate) fn undo(repo: Repo, last: &Commit) {
    let command = Command::UndoCommit(last.id.clone());
    if !crate::desk::settings().prompts.undo_commit {
        doing::run_in(repo, command);
        return;
    }
    notices::action_begins();
    let spot = open::Spot::of(&repo);
    let text = format!(
        "\u{201c}{}\u{201d} goes, and its changes come back into the list. Nothing of your files changes.",
        shown::line(&last.summary)
    );
    questions::ask(
        Question::new("Undo the last commit?", text)
            .way("Undo the commit", move || doing::run_in(repo.clone(), command.clone()))
            .with_never_again(|settings| settings.prompts.undo_commit = false)
            .of(spot),
    );
}

/// The message for what waits, with the co-authors as the box shows them. None if nothing was typed.
fn message(typed: &Typed) -> Option<String> {
    let co_authors = typed.co_authors.iter().filter_map(|person| self::person(person).ok()).collect();
    let text = CommitText { summary: typed.summary.clone(), description: typed.description.clone(), co_authors };
    (!typed.summary.trim().is_empty()).then(|| text.message())
}

/// Goes on with what waits. The typed text is the message of its commit; without one Git's own stays.
pub(crate) fn go_on(repo: Repo, typed: &Typed, ended: impl FnOnce(bool) + Send + 'static) {
    let Some(waiting) = repo.waiting() else { return ended(false) };
    let message = message(typed);
    doing::run_then(repo, Command::GoOn { waiting, message, without_hooks: typed.without_hooks }, ended);
}

/// Gives up what waits, after a question: what was solved so far goes with it.
pub(crate) fn give_up() {
    let Some((repo, waiting)) = open::repo().and_then(|repo| repo.waiting().map(|waiting| (repo, waiting))) else { return };
    let (spot, what) = (open::Spot::of(&repo), operation(waiting.operation.kind));
    let text = "Everything becomes as it was before. What you solved in the files so far goes.";
    questions::ask(
        Question::new(format!("Give up the {what}?"), text)
            .deleting("Give it up", move || doing::run_in(repo.clone(), Command::GiveUp(waiting.clone())))
            .of(spot),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(kind: ChangeKind) -> ChangeRow {
        ChangeRow {
            path: RepoPath::new("src/bow.rs").unwrap(),
            folder: "src/".into(),
            name: "bow.rs".into(),
            from: None,
            kind,
            conflict: None,
            submodule: None,
            is_untracked: false,
            tick: Tick::All,
        }
    }

    fn known(chosen: usize) -> Known {
        Known { chosen, branch: Some("main".into()), has_commits: true, ..Known::default() }
    }

    fn typed(summary: &str) -> Typed {
        Typed { summary: summary.into(), ..Typed::default() }
    }

    #[test]
    fn an_address_that_is_nobodys_at_the_service_is_told() {
        use asya_for_git_model::{AccountId, Host};
        let account = |service, emails: &[&str]| Account {
            id: AccountId { service, host: Host::parse("git.example").unwrap(), user: "7".into() },
            login: "mara".into(),
            name: "Mara Lind".into(),
            emails: emails.iter().map(ToString::to_string).collect(),
            avatar: None,
        };
        let hub = account(ServiceKind::GitHub, &["Mara@example.org"]);
        assert_eq!(unknown_address("mara@example.org", Some(&hub)), None);
        assert!(unknown_address("other@example.org", Some(&hub)).unwrap().starts_with("GitHub does not know other@example.org"));
        let hidden = "mara@users.noreply.github.com";
        assert_eq!(unknown_address(hidden, Some(&hub)), None);
        assert!(unknown_address(hidden, Some(&account(ServiceKind::GitLab, &["mara@example.org"]))).is_some());
        assert_eq!(unknown_address("other@example.org", Some(&account(ServiceKind::GitHub, &[]))), None, "it does not tell its addresses");
        assert_eq!(unknown_address("other@example.org", None), None);
    }

    #[test]
    fn what_hooks_say_comes_with_the_commit_and_goes_with_the_next_command() {
        let said = |words: &[&str]| words.iter().map(ToString::to_string).collect::<Vec<_>>();
        let hooks = Hooks::default();
        assert!(!hooks.are_shown(true), "another command has hooks as well");
        let hooks = Hooks::Run;
        assert!(!hooks.are_shown(false), "what is there is of the command before");
        assert!(hooks.are_shown(true));
        assert_eq!(hooks.ended(true), Hooks::Silent);
        let hooks = hooks.ended(false);
        assert!(hooks == Hooks::Refused && hooks.are_shown(false), "why it was not made stays to be read");
        let last = said(&["bow.rs is not formatted"]);
        assert_eq!(hooks.heard(&last, &last), Hooks::Refused, "a fetch in the background leaves it");
        assert_eq!(hooks.heard(&[], &last), Hooks::Silent, "the next command of the user");
        assert_eq!(Hooks::Run.heard(&[], &last), Hooks::Run);
        assert_eq!(Hooks::Silent.ended(false), Hooks::Silent, "another repository has come meanwhile");
    }

    #[test]
    fn the_button_says_what_it_does_or_why_not() {
        let one = button(&known(3), &typed("Longer bow"));
        assert_eq!((one.words.as_str(), one.branch.as_str(), one.reason.as_str()), ("Commit 3 files to", "main", ""));
        assert_eq!(button(&known(3), &typed("  ")).reason, "Write a summary first");
        assert_eq!(button(&known(0), &typed("Longer bow")).reason, "Choose at least one file first");
        let empty = Typed { empty: true, ..typed("Longer bow") };
        assert_eq!(button(&known(0), &empty).reason, "");
        let amends = Typed { amends: asya_for_git_model::ObjectId::parse(&"a".repeat(40)).ok(), ..typed("Longer bow") };
        assert_eq!(button(&known(0), &amends), Button { words: "Change the last commit".into(), ..Button::default() });
        assert_eq!(button(&Known { runs: true, ..known(3) }, &typed("Longer bow")).reason, "Something is running");
    }

    #[test]
    fn amending_asks_for_what_it_changes() {
        let says = |is_pushed, writes_over| {
            let text = words_of_amending(is_pushed, writes_over).1;
            (text.contains("force pushed"), text.contains("comes back afterwards"))
        };
        assert_eq!([says(false, true), says(true, false), says(true, true)], [(false, true), (true, false), (true, true)]);
    }

    #[test]
    fn what_waits_goes_on_when_all_is_solved() {
        let with = |conflicts| button(&Known { waits: Some((OperationKind::Merge, conflicts)), ..known(2) }, &typed(""));
        assert_eq!((with(0).words.as_str(), with(0).reason.as_str()), ("Go on with the merge", ""));
        assert_eq!([with(1).reason, with(2).reason], ["1 file still has a conflict", "2 files still have conflicts"]);
    }

    #[test]
    fn what_goes_on_has_the_co_authors_of_the_box() {
        assert_eq!(message(&typed("  ")), None, "the message of Git stays");
        let with = Typed { co_authors: vec!["Mara Lind <mara@example.org>".into()], ..typed("Longer bow") };
        let text = message(&with).unwrap();
        assert!(text.starts_with("Longer bow") && text.contains("Mara Lind <mara@example.org>"), "{text}");
    }

    #[test]
    fn one_file_says_it_all() {
        let only = change(ChangeKind::Added);
        let known = Known { only: Some(only.clone()), ..known(1) };
        assert_eq!(button(&known, &typed("")).reason, "");
        let Command::Commit(text, _) = command(&typed(""), Some(&only)) else { panic!("it is a commit") };
        assert_eq!(text.summary, "Create bow.rs");
        assert_eq!(suggested(Some(&change(ChangeKind::Modified))), "Update bow.rs");
        assert_eq!(suggested(None), "");
    }

    #[test]
    fn it_warns_of_what_comes_to_light_later() {
        assert!(warnings(&typed(&"a".repeat(72)), None, None, true, true).is_empty());
        assert_eq!(warnings(&typed(&"a".repeat(73)), None, None, true, true).len(), 1);
        assert!(warnings(&typed(&"a".repeat(73)), None, None, true, false).is_empty(), "the setting is off");
        assert_eq!(warnings(&typed("bow\u{202e}"), None, None, false, true).len(), 2);
        let rules = Rules {
            protected: true,
            needs_pull_request: false,
            needs_signature: false,
            no_force_push: false,
            others: vec!["names in small letters".into()],
            is_partial: false,
        };
        let told = warnings(&typed(""), Some("main"), Some(&rules), true, true);
        assert!(told.len() == 2 && told[0].starts_with("main is protected"), "{told:?}");
    }

    #[test]
    fn a_co_author_has_a_name_and_an_address() {
        assert_eq!(person(" Mara Keel <mara@example.com> "), Ok(Person { name: "Mara Keel".into(), email: "mara@example.com".into() }));
        for wrong in ["Mara", "<mara@example.com>", "Mara <mara>", "Mara <a@b> <c@d>", "Mara <@example.com>"] {
            assert!(person(wrong).is_err(), "{wrong}");
        }
    }
}
