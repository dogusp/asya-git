//! The short lists of the open repository: branches, pull requests and worktrees in the foldouts, and the files that have a conflict. Each row
//! carries what it stands for, and [`act`] does what its menu or a click says.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use asya_for_git_core::{BranchList, BranchRow, Carry, Command, Delete, HistoryOf, Leaving, PullBranch, Repo, Side, Switch, Undo};
use asya_for_git_model::{
    BranchName, Change, Check, CheckState, ConflictSide, Failure, FailureKind, ObjectId, PullRequest, PullRequestState, RemoteName,
    Revision, Upstream, Worktree, WorktreeState,
};

use crate::{
    asked, at_service, branching, changing, desk, doing,
    history::rewriting,
    kept::{self, OfOperation},
    notices,
    open::{self, Spot},
    questions::{self, Question},
    rows, shown, signing,
    system::TRASH,
};

/// So many pages of pull requests are asked for. More nobody looks through here.
const PAGES: usize = 10;

/// The group of the branch everything goes into. That one is not deleted.
const DEFAULT: &str = "Default branch";

/// Which list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Of {
    #[default]
    Branches,
    Pulls,
    Worktrees,
    Conflicts,
    Checks,
    /// What was done last, for what can be brought back.
    Operations,
    /// What was kept of one of them.
    Kept,
}

impl Of {
    /// As QML names it.
    pub(crate) fn named(name: &str) -> Self {
        match name {
            "pulls" => Self::Pulls,
            "worktrees" => Self::Worktrees,
            "conflicts" => Self::Conflicts,
            "checks" => Self::Checks,
            "operations" => Self::Operations,
            "kept" => Self::Kept,
            _ => Self::Branches,
        }
    }

    /// What one and several are called.
    const fn words(self) -> [&'static str; 2] {
        match self {
            Self::Branches => ["branch", "branches"],
            Self::Pulls => ["pull request", "pull requests"],
            Self::Worktrees => ["worktree", "worktrees"],
            Self::Conflicts => ["file", "files"],
            Self::Checks => ["check", "checks"],
            Self::Operations => ["operation", "operations"],
            Self::Kept => ["commit or file", "commits and files"],
        }
    }

    /// How many there are, for a screen reader.
    pub(crate) fn count(self, number: usize) -> String {
        let [one, several] = self.words();
        match number {
            0 => format!("No {several}"),
            1 => format!("1 {one}"),
            _ => format!("{number} {several}"),
        }
    }
}

/// What a row stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Thing {
    Branch(BranchRow),
    Pull(Box<PullRequest>),
    Worktree(Worktree),
    Conflict(Box<Change>),
    Check(Box<Check>),
    Operation(Box<Undo>),
    KeptCommit(ObjectId),
    KeptFile(Box<OfOperation>),
}

/// What no two rows have in common.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Key {
    Bytes(Vec<u8>),
    Number(u64),
    Folder(PathBuf),
}

/// A row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Item {
    pub(crate) group: &'static str,
    pub(crate) name: String,
    /// The second line.
    pub(crate) note: String,
    pub(crate) glyph: &'static str,
    /// It is where the user is.
    pub(crate) is_current: bool,
    pub(crate) ahead: u32,
    pub(crate) behind: u32,
    /// What its menu depends on, one word each: "local", "remote", "elsewhere", "default", "online", "missing", "locked", "main", "here", "lines", "staged", "page", "again", "failed", "back", "commit", "save".
    pub(crate) traits: Vec<&'static str>,
    pub(crate) thing: Thing,
}

impl rows::Row for Item {
    type Key = Key;

    fn key(&self) -> Key {
        match &self.thing {
            Thing::Branch(row) => Key::Bytes(row.reference.as_bytes().to_vec()),
            Thing::Pull(request) => Key::Number(request.number),
            Thing::Worktree(worktree) => Key::Folder(worktree.folder.clone()),
            Thing::Conflict(change) => Key::Bytes(change.path.as_bytes().to_vec()),
            Thing::Check(check) => Key::Bytes(check.key.clone().into_bytes()),
            Thing::Operation(undo) => Key::Number(undo.number),
            Thing::KeptCommit(commit) => Key::Bytes(commit.as_str().into()),
            Thing::KeptFile(file) => Key::Bytes(file.key().into_bytes()),
        }
    }
}

impl Item {
    /// By what QML names it. Names that are no Unicode can look alike there; [`find`] takes none of them then.
    pub(crate) fn id(&self) -> String {
        match &self.thing {
            Thing::Branch(row) => row.reference.to_string(),
            Thing::Pull(request) => request.number.to_string(),
            Thing::Worktree(worktree) => worktree.folder.display().to_string(),
            Thing::Conflict(change) => change.path.to_string(),
            Thing::Check(check) => check.key.clone(),
            Thing::Operation(undo) => undo.number.to_string(),
            Thing::KeptCommit(commit) => commit.to_string(),
            Thing::KeptFile(file) => file.key(),
        }
    }

    /// What a screen reader says of it.
    pub(crate) fn spoken(&self) -> String {
        let commits = |number: u32, words: &str| (number > 0).then(|| format!("{} {words}", doing::commits(number as usize)));
        let parts = [
            Some(self.name.clone()),
            self.is_current.then(|| "checked out now".to_owned()),
            commits(self.ahead, "to push"),
            commits(self.behind, "to pull"),
            Some(self.note.clone()).filter(|note| !note.is_empty()),
        ];
        parts.into_iter().flatten().collect::<Vec<_>>().join(", ")
    }
}

/// The one row that QML names.
pub(crate) fn find<'a>(rows: &'a [Item], id: &str) -> Option<&'a Item> {
    let mut found = rows.iter().filter(|row| row.id() == id);
    let first = found.next()?;
    found.next().is_none().then_some(first)
}

/// Those with `text` in the name, and pull requests also by number and author.
pub(crate) fn filtered(all: &[Item], text: &str) -> Vec<Item> {
    let text = text.trim().to_lowercase();
    let is_wanted = |item: &&Item| {
        text.is_empty()
            || item.name.to_lowercase().contains(&text)
            || matches!(item.thing, Thing::Pull(_)) && item.note.to_lowercase().contains(&text)
    };
    all.iter().filter(is_wanted).cloned().collect()
}

fn folder_name(folder: &Path) -> String {
    folder.file_name().unwrap_or(folder.as_os_str()).to_string_lossy().into_owned()
}

/// `service` is the remote whose service has pages.
fn of_branches(BranchList { default, recent, other }: BranchList, service: Option<&RemoteName>) -> Vec<Item> {
    let rows = |group: &'static str, rows: Vec<BranchRow>| rows.into_iter().map(move |row| of_branch(group, row, service));
    let default = rows(DEFAULT, default.into_iter().collect());
    default.chain(rows("Recent branches", recent)).chain(rows("Other branches", other)).collect()
}

/// What the branch is called at this remote. None if it is not there.
fn name_at(row: &BranchRow, remote: &RemoteName) -> Option<BranchName> {
    match &row.local {
        Some(_) => row.upstream.as_ref().filter(|up| up.exists && up.remote == *remote).map(|up| up.branch.clone()),
        None => row.reference.branch_at(remote),
    }
}

fn of_branch(group: &'static str, row: BranchRow, service: Option<&RemoteName>) -> Item {
    let age = std::time::SystemTime::now().duration_since(row.committed).unwrap_or_default();
    let mut notes = vec![doing::ago(age)];
    notes.extend(row.elsewhere.as_deref().map(|folder| format!("in the worktree {}", shown::line(&folder_name(folder)))));
    notes.extend(row.has_stash.then(|| "changes put aside".to_owned()));
    let gone = row.upstream.as_ref().is_some_and(|upstream| !upstream.exists);
    notes.extend(gone.then(|| "deleted at the remote".to_owned()));
    let (ahead, behind) = row.upstream.as_ref().filter(|upstream| upstream.exists).map_or((0, 0), |up| (up.ahead, up.behind));
    let mut traits = vec![if row.local.is_some() { "local" } else { "remote" }];
    traits.extend(row.elsewhere.is_some().then_some("elsewhere"));
    traits.extend((group == DEFAULT).then_some("default"));
    traits.extend(service.is_some_and(|remote| name_at(&row, remote).is_some()).then_some("online"));
    let glyph = match (row.is_current, &row.local) {
        (true, _) => "check",
        (false, Some(_)) => "branch",
        (false, None) => "web",
    };
    Item {
        group,
        name: row.name.clone(),
        note: notes.join(" · "),
        glyph,
        is_current: row.is_current,
        ahead,
        behind,
        traits,
        thing: Thing::Branch(row),
    }
}

/// "40 seconds", "3 minutes".
fn lasting(seconds: u64) -> String {
    let (number, one) = match seconds {
        0..60 => (seconds, "second"),
        60..3600 => (seconds / 60, "minute"),
        _ => (seconds / 3600, "hour"),
    };
    format!("{number} {one}{}", if number == 1 { "" } else { "s" })
}

fn of_check(check: Check) -> Item {
    let (glyph, state) = match check.state {
        CheckState::Passed => ("check", "passed"),
        CheckState::Skipped => ("minus", "left out"),
        CheckState::Running => ("sync", "runs or waits"),
        CheckState::ActionNeeded => ("bell", "waits for somebody"),
        CheckState::Cancelled => ("close", "was stopped"),
        CheckState::Failed => ("warning", "failed"),
    };
    let summary = Some(shown::line(check.summary.trim())).filter(|summary| !summary.is_empty());
    // Where it stands, or where it fell.
    let goes_by_step = matches!(check.state, CheckState::Failed | CheckState::Running);
    let step = check.steps.iter().find(|step| goes_by_step && step.state == check.state);
    let state = step.map_or_else(|| state.to_owned(), |step| format!("{state} in the step \"{}\"", shown::line(&step.name)));
    let parts = [Some(state), check.seconds.map(|seconds| format!("took {}", lasting(seconds))), summary];
    let traits = [(check.page.is_some(), "page"), (check.can_run_again, "again"), (check.state == CheckState::Failed, "failed")];
    Item {
        group: "",
        name: check.group.iter().chain([&check.name]).map(|part| shown::line(part)).collect::<Vec<_>>().join(" · "),
        note: parts.into_iter().flatten().collect::<Vec<_>>().join(" · "),
        glyph,
        is_current: false,
        ahead: 0,
        behind: 0,
        traits: traits.into_iter().filter(|(has, _)| *has).map(|(_, word)| word).collect(),
        thing: Thing::Check(Box::new(check)),
    }
}

/// The worst first. One that is told twice stands there once.
fn of_checks(mut all: Vec<Check>) -> Vec<Item> {
    all.sort_by_key(|check| std::cmp::Reverse(check.state));
    let mut seen = std::collections::HashSet::new();
    all.into_iter().filter(|check| seen.insert(check.key.clone())).map(of_check).collect()
}

/// When to ask again by itself: while a check runs.
pub(crate) fn asks_again_after(rows: &[Item]) -> Option<Duration> {
    let runs = |row: &Item| matches!(&row.thing, Thing::Check(check) if check.state == CheckState::Running);
    rows.iter().any(runs).then_some(Duration::from_secs(15))
}

const fn checks(state: CheckState) -> &'static str {
    match state {
        CheckState::Passed => "checks passed",
        CheckState::Skipped => "checks left out",
        CheckState::Running => "checks are running",
        CheckState::ActionNeeded => "a check waits for somebody",
        CheckState::Cancelled => "checks were stopped",
        CheckState::Failed => "checks failed",
    }
}

fn of_pull(request: PullRequest, mark: char, here: Option<&BranchName>) -> Item {
    let parts = [
        Some(format!("{mark}{} by {}", request.number, shown::line(&request.author))),
        (request.state == PullRequestState::Draft).then(|| "draft".to_owned()),
        request.checks.map(|state| checks(state).to_owned()),
        Some(format!("into {}", request.into)),
    ];
    let glyph = match request.checks {
        Some(CheckState::Passed) => "check",
        Some(CheckState::Failed | CheckState::ActionNeeded) => "warning",
        Some(CheckState::Running) => "sync",
        _ => "pull-request",
    };
    Item {
        group: "",
        name: shown::line(&request.title),
        note: parts.into_iter().flatten().collect::<Vec<_>>().join(" · "),
        glyph,
        is_current: !request.from_fork && here == Some(&request.from),
        ahead: 0,
        behind: 0,
        traits: Vec::new(),
        thing: Thing::Pull(Box::new(request)),
    }
}

fn of_worktree(worktree: Worktree, open: &Path) -> Item {
    let head = worktree.head.as_ref().map(|head| match (head.branch(), head.commit()) {
        (Some(branch), _) => branch.to_string(),
        (None, Some(commit)) => format!("commit {}", commit.short()),
        (None, None) => "nothing".to_owned(),
    });
    let (glyph, state, kind) = match &worktree.state {
        WorktreeState::Ready => ("folder", None, None),
        WorktreeState::Missing => ("warning", Some("its folder is missing".to_owned()), Some("missing")),
        WorktreeState::Locked(why) => {
            let why = why.as_deref().map(str::trim).filter(|why| !why.is_empty());
            ("lock", Some(why.map_or_else(|| "locked".to_owned(), |why| format!("locked: {}", shown::line(why)))), Some("locked"))
        }
    };
    let is_current = worktree.folder == open;
    Item {
        group: if worktree.main { "Main worktree" } else { "Linked worktrees" },
        name: shown::line(&folder_name(&worktree.folder)),
        note: head.into_iter().chain(state).chain([shown::line(&worktree.folder.display().to_string())]).collect::<Vec<_>>().join(" · "),
        glyph: if is_current { "check" } else { glyph },
        is_current,
        ahead: 0,
        behind: 0,
        traits: kind.into_iter().chain(worktree.main.then_some("main")).chain(is_current.then_some("here")).collect(),
        thing: Thing::Worktree(worktree),
    }
}

fn of_conflict(change: &Change) -> Option<Item> {
    let conflict = change.conflict.as_ref()?;
    let did = |side: &ConflictSide| match side {
        ConflictSide::Modified => "changed",
        ConflictSide::Added => "added",
        ConflictSide::Deleted => "deleted",
    };
    let note = match conflict.marks {
        Some(0) => "No marks are left".to_owned(),
        Some(1) => "1 place to solve".to_owned(),
        Some(number) => format!("{number} places to solve"),
        None => format!("Here {}, there {}: choose one", did(&conflict.ours), did(&conflict.theirs)),
    };
    Some(Item {
        group: "To solve",
        name: change.path.to_string(),
        note,
        glyph: if conflict.marks == Some(0) { "check" } else { "state-conflicted" },
        is_current: false,
        ahead: 0,
        behind: 0,
        traits: conflict.marks.map(|_| "lines").into_iter().collect(),
        thing: Thing::Conflict(Box::new(change.clone())),
    })
}

/// A file that is staged already: solved by hand, or joined by Git alone. Git keeps nothing staged of one that still has a conflict.
fn of_staged(change: &Change) -> Option<Item> {
    (change.conflict.is_none() && change.staged).then(|| Item {
        group: "Staged already",
        name: change.path.to_string(),
        note: "It goes into the commit".to_owned(),
        glyph: "check",
        is_current: false,
        ahead: 0,
        behind: 0,
        traits: vec!["staged"],
        thing: Thing::Conflict(Box::new(change.clone())),
    })
}

fn conflicts_of(changes: &[Change]) -> Vec<Item> {
    changes.iter().filter_map(of_conflict).chain(changes.iter().filter_map(of_staged)).collect()
}

fn conflicts(repo: &Repo) -> Vec<Item> {
    repo.status().map(|status| conflicts_of(&status.changes)).unwrap_or_default()
}

/// The commit whose checks are meant: this one, or of a branch the one that the service has.
async fn checked(repo: &Repo, subject: &str) -> Result<ObjectId, Failure> {
    let missing = || Failure::new(FailureKind::NotFound);
    let row = match branching::revision(subject) {
        Some(Revision::Object(commit)) => return Ok(commit),
        Some(Revision::Ref(_)) => branching::row(repo, subject),
        _ => repo.branch().and_then(|branch| branching::row(repo, &branch.to_ref().to_string())),
    };
    match row {
        Some(BranchRow { upstream: Some(upstream), .. }) if upstream.exists => tip_of(repo, &upstream).await?.ok_or_else(missing),
        Some(row) => Ok(row.tip),
        None => repo.status().and_then(|status| status.head.commit().cloned()).ok_or_else(missing),
    }
}

async fn tip_of(repo: &Repo, upstream: &Upstream) -> Result<Option<ObjectId>, Failure> {
    let of = HistoryOf::Of(Revision::Ref(upstream.branch.to_ref_at(&upstream.remote)));
    Ok(repo.history(&of).await?.id(0).cloned())
}

/// The remote that its service goes by.
fn service(repo: &Repo) -> Option<RemoteName> {
    repo.remote().map(|remote| remote.name)
}

/// What is known without asking anybody, so that a foldout is not empty for a moment.
pub(crate) fn known(of: Of, repo: &Repo) -> Option<Vec<Item>> {
    match of {
        Of::Branches => repo.known_branches().map(|branches| of_branches(branches.matching(""), service(repo).as_ref())),
        Of::Conflicts => Some(conflicts(repo)),
        Of::Pulls | Of::Worktrees | Of::Checks | Of::Operations | Of::Kept => None,
    }
}

/// Reads a list, and whether there are more rows than those. `subject` is for checks: the id of a commit or the full name of a branch, and nothing
/// for what is checked out. For what was kept it is the number of the operation.
pub(crate) async fn read(of: Of, repo: Repo, subject: String) -> Result<(Vec<Item>, bool), Failure> {
    match of {
        Of::Branches => Ok((of_branches(repo.all_branches().await?.matching(""), service(&repo).as_ref()), false)),
        Of::Conflicts => Ok((conflicts(&repo), false)),
        Of::Operations => Ok((kept::operations(&repo).await?, false)),
        Of::Kept => kept::contents(&repo, &subject).await,
        Of::Checks => {
            let commit = checked(&repo, &subject).await?;
            let checks = repo.checks(&commit).await?;
            Ok((of_checks(checks.all), checks.is_partial))
        }
        Of::Worktrees => {
            let open = repo.folder();
            Ok((repo.worktrees().await?.into_iter().map(|worktree| of_worktree(worktree, &open)).collect(), false))
        }
        Of::Pulls => {
            let here = repo.branch();
            let (mut rows, mut mark, mut is_partial) = (Vec::new(), None, false);
            for _ in 0..PAGES {
                let page = repo.pull_requests(mark.as_ref()).await?;
                let words = repo.account().and_then(|account| open::core()?.abilities(&account).ok());
                let sign = words.map_or('#', |(_, words)| words.number);
                rows.extend(page.items.into_iter().map(|request| of_pull(request, sign, here.as_ref())));
                is_partial |= page.left_out > 0;
                mark = page.next;
                if mark.is_none() {
                    break;
                }
            }
            // One that moved between two pages came twice.
            let mut seen = std::collections::HashSet::new();
            rows.retain(|row| seen.insert(rows::Row::key(row)));
            Ok((rows, is_partial || mark.is_some()))
        }
    }
}

/// Does with a row of this repository what its menu says: "open" is also what Enter and a click do.
pub(crate) fn act(repo: Repo, item: &Item, verb: &str) {
    match &item.thing {
        Thing::Branch(row) => act_on_branch(repo, row, verb),
        Thing::Pull(request) => act_on_pull(repo, (**request).clone(), verb),
        Thing::Worktree(worktree) => act_on_worktree(repo, worktree, verb),
        Thing::Conflict(change) => act_on_conflict(repo, change, verb),
        Thing::Check(check) => match verb {
            "again" => run_again(repo, vec![(**check).clone()]),
            _ => show_page(check.page.clone()),
        },
        Thing::Operation(undo) if verb == "back" => kept::take_back(repo, undo),
        Thing::KeptCommit(commit) if verb == "branch" => open::want("new-branch", commit.as_str()),
        // Looking at an operation is for the dialog, and a file needs a folder.
        Thing::Operation(_) | Thing::KeptCommit(_) | Thing::KeptFile(_) => {}
    }
}

/// Runs all checks again that failed and can.
pub(crate) fn run_failed_again(repo: Repo, rows: &[Item]) {
    run_again(repo, failed(rows));
}

/// Whether that would do anything.
pub(crate) fn can_run_failed(rows: &[Item]) -> bool {
    !failed(rows).is_empty()
}

fn failed(rows: &[Item]) -> Vec<Check> {
    let check = |row: &Item| match &row.thing {
        Thing::Check(check) if check.can_run_again && check.state == CheckState::Failed => Some((**check).clone()),
        _ => None,
    };
    rows.iter().filter_map(check).collect()
}

fn run_again(repo: Repo, checks: Vec<Check>) {
    notices::action_begins();
    desk::spawn(async move {
        // Some services run a whole group for one of its checks, and refuse the next one then. So one that fails stops no other.
        let (number, mut failures) = (checks.len(), Vec::new());
        for check in checks {
            failures.extend(repo.run_again(&check).await.err());
        }
        if let Some(first) = failures.first() {
            let words = match (number, failures.len()) {
                (1, _) => "The check does not run again.".to_owned(),
                (_, failed) => format!("{failed} of {number} checks do not run again."),
            };
            notices::failed(&words, first, &[]);
        }
    });
}

fn show_page(page: Option<String>) {
    let (Some(core), Some(page)) = (open::core(), page) else { return };
    desk::spawn(async move {
        if let Err(failure) = core.open_page(&page, None).await {
            notices::failed("The page could not be opened.", &failure, &[]);
        }
    });
}

/// The remote and the name there of a branch that is only at a remote.
fn there(repo: &Repo, row: &BranchRow) -> Option<(RemoteName, BranchName)> {
    repo.remotes().into_iter().find_map(|remote| row.reference.branch_at(&remote.name).map(|branch| (remote.name, branch)))
}

fn act_on_branch(repo: Repo, row: &BranchRow, verb: &str) {
    match verb {
        "open" if row.is_current => {}
        "open" => match (&row.elsewhere, &row.local) {
            (Some(folder), _) => open::open_worktree(repo.id(), folder.clone()),
            (None, Some(name)) => doing::run_in(repo, Command::Switch { to: Switch::Branch(name.clone()), carry: None }),
            (None, None) => {
                let Some((_, name)) = there(&repo, row) else { return };
                let from = Some(Revision::Ref(row.reference.clone()));
                let create = Command::CreateBranch { name: name.clone(), from, follow: true, switch: None };
                doing::run_all(repo, vec![create, Command::Switch { to: Switch::Branch(name), carry: None }], |_| {});
            }
        },
        "delete" => delete(repo, row.clone()),
        "checks" => open::want("checks", row.reference.to_string()),
        "browser" => {
            if let Some(name) = service(&repo).and_then(|remote| name_at(row, &remote)) {
                at_service::show_branch(repo, name);
            }
        }
        _ => {}
    }
}

/// Cherry-picks commits, the oldest first, to the branch they were dropped on.
pub(crate) fn cherry_pick(repo: Repo, item: &Item, commits: Vec<ObjectId>) {
    let Thing::Branch(row) = &item.thing else { return };
    notices::action_begins();
    match picks_to(row) {
        Ok(branch) => rewriting::cherry_pick_to(repo, commits, branch),
        Err(why) => notices::trouble("The commits were not cherry-picked.", &why),
    }
}

/// The branch here that can get copies of commits, or why this one can't.
fn picks_to(row: &BranchRow) -> Result<BranchName, String> {
    let name = &row.name;
    match &row.local {
        _ if row.is_current => Err(format!("{name} is checked out. Drop them on another branch.")),
        _ if row.elsewhere.is_some() => Err(format!("{name} is checked out in another worktree.")),
        Some(branch) => Ok(branch.clone()),
        None => Err(format!("{name} is only at the remote. Switch to it once, and then it can get them.")),
    }
}

/// Asks, and deletes a branch. The one that is checked out is left for the default one first.
pub(crate) fn delete(repo: Repo, row: BranchRow) {
    notices::action_begins();
    let Some(name) = row.local.clone() else {
        let Some((remote, name)) = there(&repo, &row) else { return };
        let text = format!("It is deleted at {remote}, for everybody. Right afterwards that can be taken back.");
        let (spot, command) = (Spot::of(&repo), Command::DeleteRemoteBranch(remote, name, row.tip));
        let question = Question::new(format!("Delete {}?", row.name), text);
        questions::ask(question.deleting("Delete", move || doing::run_in(repo.clone(), command.clone())).of(spot));
        return;
    };
    let default = repo.known_branches().and_then(|branches| branches.matching("").default).and_then(|row| row.local);
    let leave = match (row.is_current, default.filter(|default| *default != name)) {
        (false, _) => None,
        (true, Some(default)) => Some(default),
        (true, None) => {
            let why = "It is checked out, and there is no default branch to go to. Switch to another one first.";
            notices::trouble("The branch can't be deleted.", why);
            return;
        }
    };
    desk::spawn(async move {
        let (at_remote, is_unknown) = match row.upstream.filter(|upstream| is_its_own(&name, upstream)) {
            Some(upstream) => match tip_of(&repo, &upstream).await {
                Ok(tip) => (tip.map(|tip| (upstream.remote, upstream.branch, tip)), None),
                Err(failure) => (None, Some((upstream.remote, failure))),
            },
            None => (None, None),
        };
        questions::ask(delete_question(&repo, &name, leave.as_ref(), at_remote, is_unknown.as_ref()));
    });
}

/// Whether the branch at the remote is the same one. A branch that was made from `origin/main` and follows it must never take that with it.
fn is_its_own(name: &BranchName, upstream: &Upstream) -> bool {
    upstream.exists && upstream.branch == *name
}

/// Deletes it, after going to `leave` if it is checked out.
fn delete_commands(name: &BranchName, leave: Option<&BranchName>, at_remote: Option<(RemoteName, BranchName, ObjectId)>) -> Vec<Command> {
    let leave = leave.map(|default| Command::Switch { to: Switch::Branch(default.clone()), carry: Some(Carry::Bring) });
    leave.into_iter().chain([Command::DeleteBranch(Delete { name: name.clone(), not_merged: false, at_remote })]).collect()
}

fn delete_words(leave: Option<&BranchName>, unknown: Option<&(RemoteName, Failure)>) -> String {
    let leaves = leave.map(|default| format!("You go to {default} first, and open changes come along."));
    let stays = unknown
        .map(|(remote, failure)| format!("At {remote} it stays, as it could not be looked at there: {}", asked::of_failure(failure)));
    leaves.into_iter().chain(["Right afterwards that can be taken back.".to_owned()]).chain(stays).collect::<Vec<_>>().join(" ")
}

fn delete_question(
    repo: &Repo,
    name: &BranchName,
    leave: Option<&BranchName>,
    at_remote: Option<(RemoteName, BranchName, ObjectId)>,
    unknown: Option<&(RemoteName, Failure)>,
) -> Question {
    let text = delete_words(leave, unknown);
    let runs = |at_remote| {
        let (commands, repo) = (delete_commands(name, leave, at_remote), repo.clone());
        move || doing::run_all(repo.clone(), commands.clone(), |_| {})
    };
    let question = Question::new(format!("Delete {name}?"), text).deleting("Delete", runs(None));
    let question = match at_remote {
        Some(there) => question.deleting(format!("Delete at {} too", there.0), runs(Some(there))),
        None => question,
    };
    question.of(Spot::of(repo))
}

fn act_on_pull(repo: Repo, request: PullRequest, verb: &str) {
    match verb {
        "browser" => show_page(Some(request.page)),
        "checks" => open::want("checks", request.head.as_str()),
        "open" => {
            notices::action_begins();
            desk::spawn(check_out(repo, request));
        }
        _ => {}
    }
}

/// The answers when there are open changes, the wanted one first.
fn check_out_ways(branch: &PullBranch) -> [(&'static str, Command); 2] {
    let with = |carry| Command::CheckOutPullRequest(branch.clone(), carry);
    [("Put them aside", with(Carry::Stash { replace: false })), ("Bring them along", with(Carry::Bring))]
}

async fn check_out(repo: Repo, request: PullRequest) {
    let branch = match repo.branch_of(&request).await {
        Ok(branch) => branch,
        Err(failure) => return notices::failed("The branch of the pull request can't be reached.", &failure, &[]),
    };
    if repo.status().is_some_and(|status| status.is_clean()) {
        doing::run_in(repo, Command::CheckOutPullRequest(branch, Carry::Bring));
        return;
    }
    let text = "You have changes that are not committed. They can come along, or be put aside on this branch until you are back.";
    let question =
        check_out_ways(&branch).into_iter().fold(Question::new("Take your changes with you?", text), |question, (words, command)| {
            let repo = repo.clone();
            question.way(words, move || doing::run_in(repo.clone(), command.clone()))
        });
    questions::ask(question.of(Spot::of(&repo)));
}

fn act_on_worktree(repo: Repo, worktree: &Worktree, verb: &str) {
    let folder = worktree.folder.clone();
    let is_here = folder == repo.folder();
    let is_missing = worktree.state == WorktreeState::Missing;
    match verb {
        "open" if !is_here && !is_missing => open::open_worktree(repo.id(), folder),
        "unlock" => doing::run_in(repo, Command::LockWorktree(folder, None)),
        "delete" if !worktree.main && !is_here => remove(repo, folder, is_missing),
        "terminal" | "files" | "editor" => {
            let Some(core) = open::core() else { return };
            let verb = verb.to_owned();
            desk::spawn(async move {
                let answer = match verb.as_str() {
                    "terminal" => core.open_in_terminal(&folder).await,
                    "editor" => core.open_in_editor(&folder, None).await,
                    _ => core.open_folder(&folder, None).await,
                };
                if let Err(failure) = answer {
                    notices::failed("The folder could not be opened.", &failure, &[]);
                }
            });
        }
        _ => {}
    }
}

/// What goes with a worktree, in sentences.
fn lost(told: Leaving, is_missing: bool) -> String {
    let mut text = if is_missing {
        "Its folder is gone already; only its entry is taken away. Its branch and commits stay.".to_owned()
    } else {
        format!("Its folder goes to the {TRASH}. Its branch and commits stay.")
    };
    if told.uncommitted > 0 {
        let are = if told.uncommitted == 1 { "is" } else { "are" };
        text.push_str(&format!(" {} in it {are} not committed.", doing::files(told.uncommitted)));
    }
    if told.ignored > 0 {
        let go = if told.ignored == 1 { "goes" } else { "go" };
        text.push_str(&format!(" {} that Git ignores {go} with it.", doing::files(told.ignored)));
    }
    if told.submodules {
        text.push_str(" It has submodules: commits in them that were never pushed are nowhere else.");
    }
    text
}

fn remove(repo: Repo, folder: PathBuf, is_missing: bool) {
    notices::action_begins();
    desk::spawn(async move {
        let told = match repo.leaving(&folder).await {
            Ok(told) => told,
            Err(failure) => return notices::failed("The worktree was not deleted.", &failure, &[]),
        };
        let question = Question::new(format!("Delete the worktree {}?", shown::line(&folder_name(&folder))), lost(told, is_missing));
        let (spot, command) = (Spot::of(&repo), Command::RemoveWorktree { folder, told, for_good: false });
        questions::ask(question.deleting("Delete", move || doing::run_in(repo.clone(), command.clone())).of(spot));
    });
}

fn act_on_conflict(repo: Repo, change: &Change, verb: &str) {
    let path = change.path.clone();
    match verb {
        // One that is staged already has nothing to solve.
        "ours" | "theirs" | "solved" if change.conflict.is_none() => {}
        "ours" => doing::run_in(repo, Command::SolveWith(path, Side::Ours)),
        "theirs" => doing::run_in(repo, Command::SolveWith(path, Side::Theirs)),
        "solved" => doing::run_in(repo, Command::MarkSolved { files: vec![path], anyway: false }),
        "open" => {
            let Some(core) = open::core() else { return };
            let Some(file) = repo.path_of(&path) else { return notices::trouble(changing::NOT_OPENED, &changing::no_place(&path)) };
            desk::spawn(async move {
                if let Err(failure) = core.open_in_editor(&file, None).await {
                    notices::failed("The editor could not be opened.", &failure, &[]);
                }
            });
        }
        _ => {}
    }
}

/// Whether this failure is mended by signing in.
pub(crate) const fn needs_sign_in(failure: &Failure) -> bool {
    matches!(failure.kind, FailureKind::SignIn(_))
}

/// Opens the sign-in for the server of this repository.
pub(crate) fn sign_in() {
    match open::repo().and_then(|repo| repo.account()) {
        Some(account) => open::want("sign-in-again", signing::account_key(&account)),
        None => open::want("sign-in", ""),
    }
}

#[cfg(test)]
mod tests {
    use asya_for_git_model::{ChangeKind, CheckStep, Conflict, Head, RefName, RepoPath, Tracking};

    use super::*;

    fn branch(reference: &str) -> BranchRow {
        let name = reference.trim_start_matches("refs/heads/").trim_start_matches("refs/remotes/").to_owned();
        let reference = RefName::new(reference).unwrap();
        BranchRow {
            name,
            local: reference.branch(),
            tip: ObjectId::parse(&"a".repeat(40)).unwrap(),
            committed: std::time::SystemTime::now(),
            upstream: None,
            is_current: false,
            elsewhere: None,
            has_stash: false,
            reference,
        }
    }

    #[test]
    fn a_branch_says_all_that_its_marks_show() {
        let bow = BranchName::new("bow").unwrap();
        let upstream = Upstream { remote: RemoteName::origin(), branch: bow, exists: true, ahead: 2, behind: 1 };
        let row = BranchRow { is_current: true, has_stash: true, upstream: Some(upstream.clone()), ..branch("refs/heads/bow") };
        let item = of_branch("Recent branches", row, None);
        assert_eq!(item.spoken(), "bow, checked out now, 2 commits to push, 1 commit to pull, just now · changes put aside");
        let gone = of_branch("", BranchRow { upstream: Some(Upstream { exists: false, ..upstream }), ..branch("refs/heads/bow") }, None);
        assert_eq!((gone.ahead, gone.note.as_str()), (0, "just now · deleted at the remote"));
    }

    #[test]
    fn the_groups_come_in_their_order_and_the_filter_holds_for_all() {
        let list = BranchList {
            default: Some(branch("refs/heads/main")),
            recent: vec![branch("refs/heads/bow")],
            other: vec![branch("refs/heads/mast"), branch("refs/remotes/origin/sail")],
        };
        let all = of_branches(list, None);
        let groups: Vec<_> = all.iter().map(|item| item.group).collect();
        assert_eq!(groups, ["Default branch", "Recent branches", "Other branches", "Other branches"]);
        assert_eq!(all[3].traits, ["remote"]);
        let found = filtered(&all, " MA ");
        assert_eq!(found.iter().map(|item| item.name.as_str()).collect::<Vec<_>>(), ["main", "mast"]);
        assert_eq!(find(&all, "refs/heads/bow").map(|item| item.name.as_str()), Some("bow"));
        let twice = [all[1].clone(), all[1].clone()];
        assert_eq!(find(&twice, "refs/heads/bow"), None, "nobody knows which one is meant");
    }

    #[test]
    fn a_branch_has_a_page_only_where_it_is() {
        let origin = RemoteName::origin();
        let there = |row: BranchRow| of_branch("", row, Some(&origin)).traits.contains(&"online");
        let follows = |remote: &str, exists| {
            let upstream = Upstream {
                remote: RemoteName::new(remote).unwrap(),
                branch: BranchName::new("sam/bow").unwrap(),
                exists,
                ahead: 0,
                behind: 0,
            };
            BranchRow { upstream: Some(upstream), ..branch("refs/heads/bow") }
        };
        assert!(there(follows("origin", true)) && there(branch("refs/remotes/origin/bow")));
        assert_eq!(
            name_at(&follows("origin", true), &origin).map(|name| name.to_string()).as_deref(),
            Some("sam/bow"),
            "as it is called there"
        );
        for elsewhere in [follows("origin", false), follows("fork", true), branch("refs/heads/bow"), branch("refs/remotes/fork/bow")] {
            assert!(!there(elsewhere));
        }
    }

    #[test]
    fn commits_dropped_on_a_branch_go_there_or_it_says_why_not() {
        let bow = || branch("refs/heads/bow");
        assert_eq!(picks_to(&bow()).map(|name| name.to_string()), Ok("bow".to_owned()));
        let why = |row: BranchRow| picks_to(&row).unwrap_err();
        assert!(why(BranchRow { is_current: true, ..bow() }).contains("is checked out."));
        assert!(why(BranchRow { elsewhere: Some("/boats/bow".into()), ..bow() }).contains("another worktree"));
        assert!(why(branch("refs/remotes/origin/bow")).contains("only at the remote"));
    }

    #[test]
    fn a_worktree_says_where_it_is_and_what_is_wrong() {
        let commit = ObjectId::parse(&"b".repeat(40)).unwrap();
        let worktree = |state, main| Worktree { folder: "/boats/lamp".into(), head: Some(Head::Detached(commit.clone())), main, state };
        let item = of_worktree(worktree(WorktreeState::Missing, false), Path::new("/boats"));
        assert_eq!((item.note.as_str(), item.traits), ("commit bbbbbbb · its folder is missing · /boats/lamp", vec!["missing"]));
        let item = of_worktree(worktree(WorktreeState::Locked(Some(" ".into())), true), Path::new("/boats/lamp"));
        let hidden = of_worktree(worktree(WorktreeState::Locked(Some("mine\u{202e}\nall".into())), false), Path::new("/boats"));
        assert!(hidden.note.contains("locked: mine\\u{202e} all"), "{}", hidden.note);
        assert!(item.is_current && item.note.contains(" · locked · ") && item.traits == ["locked", "main", "here"]);
    }

    #[test]
    fn what_goes_with_a_worktree_is_said() {
        assert!(!lost(Leaving::default(), false).contains("not committed"));
        let text = lost(Leaving { uncommitted: 1, ignored: 3, submodules: true }, false);
        assert!(text.contains("1 file in it is not committed.") && text.contains("3 files that Git ignores go with it."), "{text}");
        assert!(text.contains("never pushed"));
        assert!(lost(Leaving::default(), true).contains("gone already"));
    }

    #[test]
    fn a_conflict_without_lines_has_to_be_chosen() {
        let change = |marks| Change {
            path: RepoPath::new("hull.txt").unwrap(),
            from: None,
            kind: ChangeKind::Conflicted,
            tracking: Tracking::Tracked,
            conflict: Some(Conflict { ours: ConflictSide::Modified, theirs: ConflictSide::Deleted, marks }),
            submodule: None,
            staged: false,
        };
        let item = of_conflict(&change(None)).unwrap();
        assert_eq!((item.note.as_str(), item.traits.len()), ("Here changed, there deleted: choose one", 0));
        assert_eq!(of_conflict(&change(Some(1))).unwrap().note, "1 place to solve");
        assert_eq!(of_conflict(&Change { conflict: None, ..change(None) }), None);
    }

    fn check(key: &str, state: CheckState, can_run_again: bool) -> Check {
        Check {
            key: key.into(),
            name: key.into(),
            group: Some("Build".into()),
            state,
            summary: String::new(),
            seconds: Some(125),
            page: None,
            steps: Vec::new(),
            can_run_again,
        }
    }

    #[test]
    fn the_worst_check_comes_first_and_says_how_it_stands() {
        let all =
            vec![check("lint", CheckState::Passed, true), check("test", CheckState::Failed, true), check("lint", CheckState::Passed, true)];
        let rows = of_checks(all);
        assert_eq!(rows.iter().map(|row| row.name.as_str()).collect::<Vec<_>>(), ["Build · test", "Build · lint"]);
        assert_eq!((rows[0].note.as_str(), rows[0].traits.as_slice()), ("failed · took 2 minutes", ["again", "failed"].as_slice()));
        assert_eq!(asks_again_after(&rows), None);
        let step = |name: &str, state| CheckStep { name: name.into(), state, seconds: None };
        let steps = vec![step("Compile", CheckState::Passed), step("Link", CheckState::Failed)];
        let fell = of_check(Check { steps, ..check("test", CheckState::Failed, false) });
        assert_eq!(fell.note, "failed in the step \"Link\" · took 2 minutes");
        assert!(asks_again_after(&of_checks(vec![check("test", CheckState::Running, false)])).is_some());
    }

    #[test]
    fn only_failed_checks_that_can_are_run_again() {
        let all = [(CheckState::Failed, true), (CheckState::Failed, false), (CheckState::Passed, true)];
        let all = all.into_iter().zip(["a", "b", "c"]).map(|((state, can), key)| check(key, state, can)).collect();
        assert_eq!(failed(&of_checks(all)).iter().map(|check| check.key.as_str()).collect::<Vec<_>>(), ["a"]);
    }

    #[test]
    fn a_branch_never_takes_the_one_it_was_made_from() {
        let name = |name: &str| BranchName::new(name).unwrap();
        let upstream = |branch: &str, exists| Upstream { remote: RemoteName::origin(), branch: name(branch), exists, ahead: 0, behind: 0 };
        assert!(is_its_own(&name("bow"), &upstream("bow", true)));
        assert!(!is_its_own(&name("bow"), &upstream("main", true)) && !is_its_own(&name("bow"), &upstream("bow", false)));
    }

    #[test]
    fn deleting_leaves_the_branch_first_and_takes_the_one_at_the_remote_only_if_asked() {
        let (bow, main) = (BranchName::new("bow").unwrap(), BranchName::new("main").unwrap());
        let tip = ObjectId::parse(&"a".repeat(40)).unwrap();
        let delete = |at_remote| Command::DeleteBranch(Delete { name: bow.clone(), not_merged: false, at_remote });
        assert_eq!(delete_commands(&bow, None, None), [delete(None)]);
        let there = Some((RemoteName::origin(), bow.clone(), tip));
        let leave = Command::Switch { to: Switch::Branch(main.clone()), carry: Some(Carry::Bring) };
        assert_eq!(delete_commands(&bow, Some(&main), there.clone()), [leave, delete(there)]);
        let unknown = (RemoteName::origin(), Failure::new(FailureKind::DiskFull));
        assert!(delete_words(None, Some(&unknown)).contains("At origin it stays"), "a failure is said, not passed over");
    }

    #[test]
    fn a_pull_request_takes_open_changes_along_or_puts_them_aside() {
        let bow = BranchName::new("bow").unwrap();
        let branch = PullBranch { remote: RemoteName::origin(), address: None, source: bow.to_ref(), name: bow };
        let [(aside, first), (along, second)] = check_out_ways(&branch);
        assert_eq!((aside, first), ("Put them aside", Command::CheckOutPullRequest(branch.clone(), Carry::Stash { replace: false })));
        assert_eq!((along, second), ("Bring them along", Command::CheckOutPullRequest(branch, Carry::Bring)));
    }

    #[test]
    fn staged_files_stand_under_those_to_solve() {
        let change = |path: &str, conflict, staged| Change {
            path: RepoPath::new(path).unwrap(),
            from: None,
            kind: ChangeKind::Modified,
            tracking: Tracking::Tracked,
            conflict,
            submodule: None,
            staged,
        };
        let conflict = Conflict { ours: ConflictSide::Modified, theirs: ConflictSide::Modified, marks: Some(1) };
        let rows = conflicts_of(&[change("a", None, true), change("b", None, false), change("c", Some(conflict), false)]);
        assert_eq!(rows.iter().map(|row| (row.name.as_str(), row.group)).collect::<Vec<_>>(), [("c", "To solve"), ("a", "Staged already")]);
    }

    #[test]
    fn each_list_counts_in_its_own_words() {
        let words = [Of::Branches.count(0), Of::named("pulls").count(1), Of::Worktrees.count(3)];
        assert_eq!(words, ["No branches", "1 pull request", "3 worktrees"]);
    }
}
