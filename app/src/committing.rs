//! The box for the next commit (docs/DESIGN.md §3): what its button says and whether it can be pressed, what it warns of, and the questions before a
//! commit is made, changed or undone.

use std::sync::Arc;

use asya_for_git_core::{ChangeFilter, ChangeRow, Changes, Command, CommitOptions, Repo, Seen, Tick};
use asya_for_git_model::{
    Account, ChangeKind, Commit, CommitText, ObjectId, OperationKind, Person, RepoPath, Rules, ServiceKind, is_hidden,
};
use asya_for_git_store::Draft;

use crate::{
    branching, changing,
    doing::{self, files},
    listed,
    notices::{self, Act, Banner, Kind},
    open::{self, Spot},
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
    pub(crate) amends: Option<ObjectId>,
    pub(crate) without_hooks: bool,
    pub(crate) sign_off: bool,
    pub(crate) empty: bool,
}

/// `Name <address>`, as the box shows and keeps them.
fn written(person: &Person) -> String {
    format!("{} <{}>", person.name, person.email)
}

impl Typed {
    /// The message, to be kept.
    pub(crate) fn draft(&self) -> Draft {
        Draft::new(self.summary.clone(), self.description.clone(), self.co_authors.clone())
    }

    /// Takes the kept message, and says whether it is another than what stood here. While a commit is changed its own stays.
    pub(crate) fn take(&mut self, kept: Option<Draft>) -> bool {
        if self.amends.is_some() {
            return false;
        }
        let kept = kept.map(|draft| (draft.summary, draft.description, draft.co_authors)).unwrap_or_default();
        if (&self.summary, &self.description, &self.co_authors) == (&kept.0, &kept.1, &kept.2) {
            return false;
        }
        (self.summary, self.description, self.co_authors) = kept;
        true
    }

    /// From now on this commit is changed, and its message stands here. The one before is the kept draft already.
    pub(crate) fn amend(&mut self, commit: &Commit) {
        self.summary.clone_from(&commit.summary);
        self.description.clone_from(&commit.body);
        self.co_authors = commit.co_authors.iter().map(written).collect();
        self.amends = Some(commit.id.clone());
    }

    /// The commit was changed, or is not to be changed any more: the kept draft stands here again, whatever came meanwhile. What was typed for the commit
    /// and is nowhere else is given back, so that it is not lost. `known`: what needs no keeping, because it was filled in or sent. `last`: the newest
    /// commit, which may have been made with these words in another way.
    pub(crate) fn end_amending(&mut self, known: &Self, kept: Option<Draft>, last: Option<&Commit>) -> Option<Draft> {
        self.amends.take()?;
        let now = self.draft();
        let is_known = now == known.draft() || now.is_empty() || last.is_some_and(|last| self.is_in(last));
        self.take(kept);
        (!is_known).then_some(now)
    }

    /// Whether a commit says all of this. It can say more: who signs it off.
    fn is_in(&self, commit: &Commit) -> bool {
        let people: Vec<_> = commit.co_authors.iter().map(written).collect();
        commit.summary.trim() == self.summary.trim()
            && commit.body.trim().starts_with(self.description.trim())
            && self.co_authors.iter().all(|person| people.contains(person))
    }
}

/// Two messages as one, of which nothing is lost: the second stands below the first.
fn joined(first: Option<Draft>, second: Draft) -> Draft {
    let Some(mut all) = first.filter(|draft| !draft.is_empty()) else { return second };
    let mut below = vec![second.description];
    if all.summary.trim().is_empty() {
        all.summary = second.summary;
    } else {
        below.insert(0, second.summary);
    }
    for text in below.into_iter().filter(|text| !text.trim().is_empty()) {
        if !all.description.trim().is_empty() {
            all.description.push_str("\n\n");
        }
        all.description.push_str(&text);
    }
    for person in second.co_authors {
        if !all.co_authors.contains(&person) {
            all.co_authors.push(person);
        }
    }
    all
}

/// Offers what was typed to change a commit, now that it is not changed with it. The banner stays until the user decides. `then`: the draft is another one.
pub(crate) fn offer(repo: Repo, of: Spot, left: Draft, then: Act) {
    // The banner stays while the user goes to another repository.
    let name = Some(listed::name(of.id)).filter(|name| !name.is_empty()).unwrap_or_else(|| of.folder.display().to_string());
    offer_with(format!("What you typed to change the last commit of {name} was not used."), repo, of, left, then);
}

fn offer_with(text: String, repo: Repo, of: Spot, left: Draft, then: Act) {
    let keep = move || {
        // Another worktree of it has a draft of its own.
        if Spot::of(&repo) == of {
            repo.keep_draft(joined(repo.draft(), left.clone()));
            then();
        } else {
            let text = format!("What you typed to change the last commit belongs to {}. Open that first.", of.folder.display());
            offer_with(text, repo.clone(), of.clone(), left.clone(), Arc::clone(&then));
        }
    };
    notices::show(Banner::new(Kind::Info, text).with_action("Keep it for the next commit", Arc::new(keep)));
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
    pub(crate) head: Option<ObjectId>,
    /// The files themselves.
    pub(crate) changes: Option<Arc<Changes>>,
    /// Something writes.
    pub(crate) runs: bool,
}

/// What the button and the list say a commit would be made of. The core holds the commit to what it had itself at the press ([`Seen`]); this is for the moment
/// in which the window still shows what was before that.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OnScreen {
    branch: Option<String>,
    head: Option<ObjectId>,
    waits: Option<OperationKind>,
    /// Those that are chosen.
    files: Vec<(RepoPath, Tick)>,
}

impl Known {
    /// There can be very many files: not on Qt's thread.
    pub(crate) fn on_screen(&self) -> OnScreen {
        let files = self.changes.iter().flat_map(|changes| chosen(changes)).map(|change| (change.path, change.tick)).collect();
        OnScreen { branch: self.branch.clone(), head: self.head.clone(), waits: self.waits.map(|(kind, _)| kind), files }
    }
}

fn chosen(changes: &Changes) -> impl Iterator<Item = ChangeRow> + use<> {
    changes.window(0, changes.count()).into_iter().filter(|change| change.tick != Tick::Nothing)
}

/// The title for a commit that was not made.
pub(crate) const NOT_MADE: &str = "The commit was not made. Your message and changes are still here.";
/// Why, where the user has to look before pressing again. It is never made of what they did not see.
pub(crate) const CHANGED: &str = "The branch or the files changed meanwhile. Look at them and press again.";
pub(crate) const MESSAGE_CHANGED: &str = "The message was changed meanwhile. Look at it and press again.";
pub(crate) const NOT_READ: &str = "The repository can't be read now. Press again in a moment.";

/// The button was pressed: what was typed and seen then, which is what the commit is made of, however long the questions stand open.
#[derive(Debug, Clone)]
pub(crate) struct Pressed {
    pub(crate) held: Typed,
    /// The only file, for the summary.
    pub(crate) only: Option<ChangeRow>,
    pub(crate) seen: Seen,
}

/// What comes next after the press and after each answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Next {
    /// The message is another one: nothing is committed.
    Stop,
    AskHidden,
    AskLarge,
    Commit,
}

/// `then` was typed at the press, `now` stands in the box. `hidden` and `large`: how many files are still to be asked about.
pub(crate) fn next(then: &Typed, now: &Typed, hidden: usize, large: usize) -> Next {
    if then != now {
        Next::Stop
    } else if hidden > 0 {
        Next::AskHidden
    } else if large > 0 {
        Next::AskLarge
    } else {
        Next::Commit
    }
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

/// What is known now. It goes over all files: not on Qt's thread.
pub(crate) fn known(repo: &Repo) -> Known {
    let Some(status) = repo.status() else { return Known { runs: repo.running().is_some(), ..Known::default() } };
    let changes = repo.changes(&ChangeFilter::default());
    let count = changes.as_ref().map_or(0, Changes::chosen);
    let only = changes.as_ref().filter(|_| count == 1).and_then(|changes| chosen(changes).next());
    let waits = status.operation.as_ref().filter(|operation| is_ours(operation.kind));
    Known {
        chosen: count,
        only,
        waits: waits.map(|operation| (operation.kind, branching::unsolved(&status))),
        branch: status.head.branch().map(ToString::to_string),
        head: status.head.commit().cloned(),
        changes: changes.map(Arc::new),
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
        OperationKind::CherryPick => "cherry-pick",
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
            (_, 0) if lacks_summary(typed, kind) => "Write a summary too, or what you typed would not be in the commit".into(),
            (_, 0) => String::new(),
            (_, left) => branching::stuck(left),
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
/// `ruled`: what the branch is called at the remote, and what was told of its rules. `says_length`: the user wants to hear of a long summary.
pub(crate) fn warnings(typed: &Typed, ruled: Option<(&str, &Rules)>, has_identity: bool, says_length: bool) -> Vec<String> {
    let mut all = Vec::new();
    let length = typed.summary.chars().count();
    if says_length && length > LONG {
        all.push(format!("The summary has {length} letters. Past {LONG} it is cut short in lists; the rest fits into the description."));
    }
    if [&typed.summary, &typed.description].into_iter().any(|text| text.chars().any(|c| is_hidden(c) && !matches!(c, '\n' | '\t'))) {
        all.push("The message has characters in it that can't be seen.".into());
    }
    if let Some((branch, rules)) = ruled {
        let before = all.len();
        if rules.protected || rules.needs_pull_request {
            all.push(format!("{branch} is protected, so these commits can't be pushed to it. Make a branch for them."));
        }
        if rules.needs_signature {
            all.push(format!("{branch} takes only signed commits."));
        }
        all.extend(rules.others.iter().map(|rule| format!("A rule of {branch}: {rule}")));
        // Where nothing at all was told this would stand at every commit, and say nothing that helps.
        if rules.is_partial && all.len() > before {
            all.push(format!("{branch} may have more rules. The service does not show you all of them."));
        }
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

/// The commit as the core takes it: of exactly what was seen, or none.
pub(crate) fn command(pressed: &Pressed) -> Command {
    let Typed { amends, without_hooks, sign_off, empty, .. } = pressed.held.clone();
    let options = CommitOptions { seen: Some(pressed.seen.clone()), amend: amends, without_hooks, sign_off, empty };
    Command::Commit(text(&pressed.held, pressed.only.as_ref()), options)
}

fn text(typed: &Typed, only: Option<&ChangeRow>) -> CommitText {
    let summary = if typed.summary.trim().is_empty() && typed.amends.is_none() { suggested(only) } else { typed.summary.clone() };
    CommitText {
        summary,
        description: typed.description.clone(),
        co_authors: typed.co_authors.iter().filter_map(|person| self::person(person).ok()).collect(),
    }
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
    let text = if hidden == 1 { "It is included, but" } else { "They are included, but" };
    Question::new(format!("Commit {what} as well?"), format!("{text} not in the list as you see it now."))
        .way("Commit all", go_on)
        .with_never_again(|settings| settings.prompts.commit_hidden_files = false)
}

/// The chosen files that are over what the service takes, those that Git LFS keeps too. It looks at the disk: not on Qt's thread.
pub(crate) fn too_large(repo: &Repo, known: &Known) -> Vec<RepoPath> {
    if repo.account().is_none_or(|account| account.service != ServiceKind::GitHub) {
        return Vec::new();
    }
    let is_large = |change: &ChangeRow| {
        let size = repo.path_of(&change.path).and_then(|path| std::fs::symlink_metadata(path).ok()).map_or(0, |file| file.len());
        size > GITHUB_LIMIT
    };
    known.changes.iter().flat_map(|changes| chosen(changes)).filter(is_large).map(|change| change.path).collect()
}

/// Without those that Git LFS keeps: the service gets only a note of them. If nobody can tell, it is asked about them.
pub(crate) async fn without_kept(repo: &Repo, mut large: Vec<RepoPath>) -> Vec<RepoPath> {
    let kept = repo.kept_in_lfs(&large).await.unwrap_or_default();
    large.retain(|path| !kept.contains(path));
    large
}

pub(crate) fn question_of_large(repo: &Repo, large: &[RepoPath], go_on: impl Fn() + Send + Sync + 'static) -> Question {
    let text = "GitHub refuses files over 100 MB, so a push with them would fail. Git LFS can keep them beside the repository.";
    let (words, keep) = changing::way_into_lfs(repo, large);
    Question::new(format!("Commit {} over 100 MB?", files(large.len())), text)
        .about(large.iter().map(ToString::to_string))
        .way(words, keep)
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

/// Whether something was typed for what waits that would be in no commit. In a rebase each commit has its own message, and what is typed stays the draft.
fn lacks_summary(typed: &Typed, kind: OperationKind) -> bool {
    kind != OperationKind::Rebase
        && typed.summary.trim().is_empty()
        && (!typed.description.trim().is_empty() || !typed.co_authors.is_empty())
}

/// The message for what waits, with the co-authors as the box shows them. None if nothing was typed, and in a rebase.
fn message(typed: &Typed, kind: OperationKind) -> Option<String> {
    let co_authors = typed.co_authors.iter().filter_map(|person| self::person(person).ok()).collect();
    let text = CommitText { summary: typed.summary.clone(), description: typed.description.clone(), co_authors };
    (kind != OperationKind::Rebase && !typed.summary.trim().is_empty()).then(|| text.message())
}

/// Goes on with what waits. The typed text is the message of its commit; without one Git's own stays.
pub(crate) fn go_on(repo: Repo, typed: &Typed, ended: impl FnOnce(bool) + Send + 'static) {
    let Some(waiting) = repo.waiting() else { return ended(false) };
    let message = message(typed, waiting.operation.kind);
    branching::go_on(repo, waiting, message, typed.without_hooks, ended);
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
    use std::time::SystemTime;

    use asya_for_git_model::Signature;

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
        Known { chosen, branch: Some("main".into()), ..Known::default() }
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
        let amends = Typed { amends: ObjectId::parse(&"a".repeat(40)).ok(), ..typed("Longer bow") };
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
    fn what_the_window_does_not_show_yet_is_not_committed() {
        let file = |name: &str, tick| (RepoPath::new(name).unwrap(), tick);
        let shown = OnScreen {
            branch: Some("main".into()),
            head: ObjectId::parse(&"a".repeat(40)).ok(),
            waits: None,
            files: vec![file("bow.rs", Tick::All)],
        };
        let others = [
            OnScreen { branch: Some("longer-bow".into()), ..shown.clone() },
            OnScreen { head: ObjectId::parse(&"b".repeat(40)).ok(), ..shown.clone() },
            OnScreen { waits: Some(OperationKind::Merge), ..shown.clone() },
            OnScreen { files: vec![file("bow.rs", Tick::All), file("plan.log", Tick::All)], ..shown.clone() },
            OnScreen { files: vec![file("bow.rs", Tick::Some)], ..shown.clone() },
        ];
        assert!(others.iter().all(|other| *other != shown));
    }

    #[test]
    fn each_question_is_asked_once_and_another_message_stops_it() {
        let then = typed("Longer bow");
        let steps = [(2, 1), (0, 1), (0, 0)].map(|(hidden, large)| next(&then, &then, hidden, large));
        assert_eq!(steps, [Next::AskHidden, Next::AskLarge, Next::Commit]);
        for (hidden, large) in [(2, 1), (0, 0)] {
            assert_eq!(next(&then, &typed("Longer bows"), hidden, large), Next::Stop);
        }
    }

    #[test]
    fn nothing_typed_for_a_merge_is_left_out_without_a_word() {
        let reason = |kind, typed: &Typed| button(&Known { waits: Some((kind, 0)), ..known(2) }, typed).reason;
        let more = Typed { description: "Both sails stay.".into(), ..typed("") };
        let people = Typed { co_authors: vec!["Mara Lind <mara@example.org>".into()], ..typed(" ") };
        assert!(reason(OperationKind::Merge, &more).contains("summary") && reason(OperationKind::Merge, &people).contains("summary"));
        assert_eq!(reason(OperationKind::Rebase, &more), "", "no message is taken there, and the draft stays");
        assert_eq!(reason(OperationKind::Merge, &Typed { summary: "Join the sails".into(), ..more }), "");
    }

    fn commit(letter: &str, summary: &str, body: &str) -> Commit {
        let person = Person { name: "Mara Lind".into(), email: "mara@example.org".into() };
        let author = Signature { person: person.clone(), time: SystemTime::UNIX_EPOCH, offset: 0 };
        Commit {
            id: ObjectId::parse(&letter.repeat(40)).unwrap(),
            parents: Vec::new(),
            summary: summary.into(),
            body: body.into(),
            author: author.clone(),
            committer: author,
            co_authors: vec![person],
            tags: Vec::new(),
        }
    }

    #[test]
    fn the_draft_of_the_next_commit_survives_an_amend() {
        let kept = Some(Draft::new("The next one", "Not yet", Vec::new()));
        let mut held = Typed::default();
        assert!(held.take(kept.clone()) && !held.take(kept.clone()));
        held.amend(&commit("a", "Longer bow", "It was short."));
        assert_eq!(held.co_authors, ["Mara Lind <mara@example.org>"]);
        assert!(!held.take(Some(Draft::new("", "", Vec::new()))), "its own message stays while it is changed");
        let filled = held.clone();
        held.summary = "A longer bow".into();
        let sent = held.clone();
        assert_eq!(held.clone().end_amending(&sent, kept.clone(), None), None, "what was sent is in the commit");
        // The news of the new commit can be here before the command has ended.
        let made = commit("b", "A longer bow", "It was short.\n\nSigned-off-by: Mara Lind <mara@example.org>");
        assert_eq!(held.end_amending(&filled, kept.clone(), Some(&made)), None);
        assert_eq!((held.draft(), held.amends.as_ref()), (Draft::new("The next one", "Not yet", Vec::new()), None));
        assert_eq!(held.end_amending(&filled, None, None), None);
        assert_eq!(held.summary, "The next one", "it is over only once");
    }

    #[test]
    fn what_was_typed_for_a_commit_that_is_not_changed_is_given_back() {
        let (last, elsewhere) = (commit("a", "Longer bow", ""), commit("b", "Paint the hull", ""));
        let mut held = Typed::default();
        held.amend(&last);
        let filled = held.clone();
        assert_eq!(held.clone().end_amending(&filled, None, Some(&elsewhere)), None, "nothing was typed");
        held.description = "Two planks more.".into();
        let typed = held.draft();
        assert_eq!(held.end_amending(&filled, None, Some(&elsewhere)), Some(typed));
        assert_eq!(held, Typed::default());
    }

    #[test]
    fn two_messages_become_one_without_a_loss() {
        let people = |name: &str| vec![format!("{name} <{name}@example.org>")];
        let left = || Draft::new("Longer bow", "Two planks more.", people("mara"));
        assert!(joined(None, left()) == left() && joined(Some(Draft::new("", "", Vec::new())), left()) == left());
        let both = joined(Some(Draft::new("The next one", "Not yet", people("tove"))), left());
        assert_eq!((both.summary.as_str(), both.description.as_str()), ("The next one", "Not yet\n\nLonger bow\n\nTwo planks more."));
        assert_eq!(both.co_authors, [people("tove"), people("mara")].concat());
        let without = joined(Some(Draft::new("", "Not yet", people("mara"))), left());
        assert_eq!((without.summary.as_str(), without.description.as_str()), ("Longer bow", "Not yet\n\nTwo planks more."));
        assert_eq!(without.co_authors.len(), 1);
    }

    #[test]
    fn what_goes_on_has_the_co_authors_of_the_box() {
        let merge = OperationKind::Merge;
        assert_eq!(message(&typed("  "), merge), None, "the message of Git stays");
        let with = Typed { co_authors: vec!["Mara Lind <mara@example.org>".into()], ..typed("Longer bow") };
        assert_eq!(message(&with, OperationKind::Rebase), None, "each commit has its own there");
        let text = message(&with, merge).unwrap();
        assert!(text.starts_with("Longer bow") && text.contains("Mara Lind <mara@example.org>"), "{text}");
    }

    #[test]
    fn one_file_says_it_all() {
        let only = change(ChangeKind::Added);
        let known = Known { only: Some(only.clone()), ..known(1) };
        assert_eq!(button(&known, &typed("")).reason, "");
        assert_eq!(text(&typed(""), Some(&only)).summary, "Create bow.rs");
        assert_eq!(suggested(Some(&change(ChangeKind::Modified))), "Update bow.rs");
        assert_eq!(suggested(None), "");
    }

    #[test]
    fn it_warns_of_what_comes_to_light_later() {
        assert!(warnings(&typed(&"a".repeat(72)), None, true, true).is_empty());
        assert_eq!(warnings(&typed(&"a".repeat(73)), None, true, true).len(), 1);
        assert!(warnings(&typed(&"a".repeat(73)), None, true, false).is_empty(), "the setting is off");
        assert_eq!(warnings(&typed("bow\u{202e}"), None, false, true).len(), 2);
        let of = |rules: &Rules| warnings(&typed(""), Some(("main", rules)), true, true);
        let rules = Rules { protected: true, others: vec!["names in small letters".into()], ..Rules::default() };
        let told = of(&rules);
        assert!(told.len() == 2 && told[0].starts_with("main is protected"), "{told:?}");
        let told = of(&Rules { is_partial: true, ..rules });
        assert!(told.len() == 3 && told[2].starts_with("main may have more rules"), "{told:?}");
        // A forced push is no matter of a commit, and that rules are kept back alone is none either.
        assert!(of(&Rules { is_partial: true, no_force_push: true, ..Rules::default() }).is_empty());
    }

    #[test]
    fn a_co_author_has_a_name_and_an_address() {
        assert_eq!(person(" Mara Keel <mara@example.com> "), Ok(Person { name: "Mara Keel".into(), email: "mara@example.com".into() }));
        for wrong in ["Mara", "<mara@example.com>", "Mara <mara>", "Mara <a@b> <c@d>", "Mara <@example.com>"] {
            assert!(person(wrong).is_err(), "{wrong}");
        }
    }
}
