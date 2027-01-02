//! What is checked out and what waits in the middle, the commands for branches and worktrees, and what a merge or rebase will do.

use std::path::{Path, PathBuf};

use asya_for_git_core::{Ahead, BranchRow, Checkout, Command, MergeKind, MergePreview, Repo, Waiting};
use asya_for_git_model::{BranchName, Change, Head, ObjectId, Operation, OperationKind, RefName, RemoteName, Revision, Status};

use crate::{
    adding,
    commands::{CommandId, Handler, Table},
    desk, doing, items, open,
    questions::{self, Question},
};

/// What the toolbar shows, and the dialog for what waits.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[allow(clippy::struct_excessive_bools, reason = "each decides over another button")]
pub(crate) struct Standing {
    pub(crate) branch: String,
    /// Over it: "Current branch".
    pub(crate) caption: &'static str,
    pub(crate) worktree: String,
    /// Something waits for the user.
    pub(crate) waits: bool,
    pub(crate) title: String,
    pub(crate) text: String,
    /// What the two sides of a conflict are called.
    pub(crate) ours: String,
    pub(crate) theirs: &'static str,
    /// It goes on from here; a search for a bad commit and patches from mails only in the terminal.
    pub(crate) can_go_on: bool,
    pub(crate) can_skip: bool,
    /// Why it can't go on yet. Empty if it can.
    pub(crate) stuck: String,
    /// What waits, as it was when it was shown. Going on and giving up are about that, and about nothing that came after it.
    pub(crate) waiting: Option<Waiting>,
}

fn standing(status: Option<&Status>, folder: &Path, main: &Path) -> Standing {
    let worktree = if folder == main { "Main".to_owned() } else { name_of(folder) };
    let Some(status) = status else {
        return Standing { branch: "…".into(), caption: "Current branch", worktree, ..Standing::default() };
    };
    let (caption, branch) = match (&status.head, status.operation.as_ref().and_then(|waits| waits.branch.as_ref())) {
        (Head::Branch(name, _) | Head::Unborn(name), _) => ("Current branch", name.to_string()),
        (Head::Detached(_), Some(name)) => ("In the middle of", name.to_string()),
        (Head::Detached(commit), None) => ("No branch, at commit", commit.short().to_owned()),
    };
    let standing = Standing { branch, caption, worktree, ..Standing::default() };
    match &status.operation {
        Some(operation) => Standing { stuck: stuck(unsolved(status)), ..waiting(operation, standing) },
        None => standing,
    }
}

/// How many files still have a conflict. One without marks is solved: going on tells Git so.
pub(crate) fn unsolved(status: &Status) -> usize {
    status.conflicts().filter(|change| !is_solved(change)).count()
}

fn is_solved(change: &Change) -> bool {
    change.conflict.is_some_and(|conflict| conflict.marks == Some(0))
}

/// Why what waits can't go on with so many files that have a conflict. Empty for none.
pub(crate) fn stuck(unsolved: usize) -> String {
    match unsolved {
        0 => String::new(),
        1 => "1 file still has a conflict".to_owned(),
        left => format!("{left} files still have conflicts"),
    }
}

fn name_of(folder: &Path) -> String {
    folder.file_name().unwrap_or(folder.as_os_str()).to_string_lossy().into_owned()
}

fn waiting(operation: &Operation, standing: Standing) -> Standing {
    use OperationKind as K;
    let (branch, keep) = (&standing.branch, format!("Keep {}", standing.branch));
    let (title, ours, theirs) = match operation.kind {
        K::Merge | K::Squash => (format!("Merging into {branch}"), keep, "Take what comes in"),
        K::Rebase => (format!("Rebasing {branch}"), "Keep the other branch".to_owned(), "Take your commit"),
        K::CherryPick => (format!("Cherry-picking to {branch}"), keep, "Take the cherry-picked commit"),
        K::Revert => (format!("Reverting commits on {branch}"), keep, "Take it back"),
        K::Bisect => ("Searching for a commit".to_owned(), String::new(), ""),
        K::ApplyMail => ("Applying patches".to_owned(), String::new(), ""),
    };
    let can_go_on = !matches!(operation.kind, K::Bisect | K::ApplyMail);
    let text = if can_go_on {
        let other = operation.other.as_ref().map(|other| format!(" It is at commit {}.", other.short())).unwrap_or_default();
        let step = operation.step.map(|(at, all)| format!(" Step {at} of {all}.")).unwrap_or_default();
        format!("It waits until what both sides changed is solved.{other}{step}")
    } else {
        "This was begun in the terminal, and goes on or ends there.".to_owned()
    };
    let can_skip = matches!(operation.kind, K::Rebase | K::CherryPick | K::Revert);
    Standing { waits: true, title, text, ours, theirs, can_go_on, can_skip, ..standing }
}

/// How the open repository stands, and which one that is.
pub(crate) fn now() -> (Standing, Option<Repo>) {
    let Some(repo) = open::repo() else {
        let none = Standing { branch: "None".into(), caption: "Current branch", worktree: "None".into(), ..Standing::default() };
        return (none, None);
    };
    let folder = repo.folder();
    let standing = standing(repo.status().as_deref(), &folder, &main_folder(&repo));
    (Standing { waiting: repo.waiting(), ..standing }, Some(repo))
}

/// The folder of the main worktree.
pub(crate) fn main_folder(repo: &Repo) -> PathBuf {
    let state = desk::state();
    let saved = state.repository(repo.id());
    saved.map_or_else(|| repo.folder(), |saved| saved.main_worktree.clone().unwrap_or_else(|| saved.folder.clone()))
}

/// Goes on with what waits. Files that have no marks left are taken as solved first. Without a message Git's own stays.
pub(crate) fn go_on(repo: Repo, waiting: Waiting, message: Option<String>, without_hooks: bool, ended: impl FnOnce(bool) + Send + 'static) {
    let status = repo.status();
    let files: Vec<_> =
        status.iter().flat_map(|status| status.conflicts()).filter(|change| is_solved(change)).map(|change| change.path.clone()).collect();
    let solve = (!files.is_empty()).then_some(Command::MarkSolved { files, anyway: false });
    let go_on = Command::GoOn { waiting, message, without_hooks };
    doing::run_all(repo, solve.into_iter().chain([go_on]).collect(), ended);
}

/// Leaves out the commit that waits.
pub(crate) fn skip(repo: Repo, waiting: Waiting) {
    doing::run_in(repo, Command::Skip(waiting));
}

/// Gives up what waits, after a question: what was solved already goes.
pub(crate) fn give_up(repo: Repo, waiting: Waiting) {
    let spot = open::Spot::of(&repo);
    let question = Question::new(
        "Give it up?",
        "Everything is as it was before it began. What you have solved since then goes, and there is no way back to it.",
    );
    questions::ask(question.deleting("Give it up", move || doing::run_in(repo.clone(), Command::GiveUp(waiting.clone()))).of(spot));
}

/// The commands that belong here.
pub(crate) fn add_to(table: &mut Table) {
    use CommandId as C;
    for id in [
        C::Worktrees,
        C::Branches,
        C::NewWorktree,
        C::NewBranch,
        C::RenameBranch,
        C::Merge,
        C::SquashAndMerge,
        C::Rebase,
        C::PreviewPullRequest,
    ] {
        table.handle(id, Handler::Window);
    }
    table.handle(C::DeleteBranch, Handler::does(delete));
    table.handle(C::UpdateFromDefault, Handler::does(update));
}

pub(crate) fn rows(repo: &Repo) -> Vec<BranchRow> {
    let Some(list) = repo.known_branches().map(|branches| branches.matching("")) else { return Vec::new() };
    list.default.into_iter().chain(list.recent).chain(list.other).collect()
}

fn delete() {
    let Some(repo) = open::repo() else { return };
    if let Some(row) = rows(&repo).into_iter().find(|row| row.is_current) {
        items::delete(repo, row);
    }
}

fn update() {
    let Some(repo) = open::repo() else { return };
    if let Some(row) = repo.known_branches().and_then(|branches| branches.matching("").default) {
        doing::run_in(repo, Command::Merge { other: row.reference, seen: row.tip, kind: MergeKind::Merge });
    }
}

/// Where something begins: a full name of a ref, an id of a commit, or nothing for what is checked out.
pub(crate) fn revision(key: &str) -> Option<Revision> {
    if key.is_empty() {
        Some(Revision::Head)
    } else if key.starts_with("refs/") {
        RefName::new(key).ok().map(Revision::Ref)
    } else {
        ObjectId::parse(key).ok().map(Revision::Object)
    }
}

/// The name that a typed one becomes, or what is wrong with it: nothing yet, while nothing was typed.
pub(crate) fn named(typed: &str, taken: &[String], old: Option<&str>) -> Result<BranchName, &'static str> {
    if typed.trim().is_empty() {
        return Err("");
    }
    let name = BranchName::suggested(typed).ok_or("Git takes no such name.")?;
    let text = name.to_string().to_lowercase();
    // Most disks know no difference between large and small letters, and Git keeps a branch in a file of its name.
    let is_taken = taken.iter().any(|known| Some(known.as_str()) != old && known.to_lowercase() == text);
    if is_taken { Err("There is a branch of this name already.") } else { Ok(name) }
}

/// The branch with this full name.
pub(crate) fn row(repo: &Repo, reference: &str) -> Option<BranchRow> {
    rows(repo).into_iter().find(|row| row.reference.to_string() == reference)
}

/// The first ten, and how many more there are.
pub(crate) fn some(all: &[String]) -> Vec<String> {
    const SHOWN: usize = 10;
    let more = all.len().saturating_sub(SHOWN);
    all.iter().take(SHOWN).cloned().chain((more > 0).then(|| format!("and {more} more"))).collect()
}

/// The names of the branches here.
pub(crate) fn names(repo: &Repo) -> Vec<String> {
    rows(repo).into_iter().filter_map(|row| row.local).map(|name| name.to_string()).collect()
}

/// Where a new worktree goes if nobody says otherwise: beside the main one, "lamp-longer-bow".
pub(crate) fn worktree_folder(main: &Path, branch: &str) -> PathBuf {
    let name = format!("{}-{}", name_of(main), branch.replace('/', "-"));
    main.parent().unwrap_or(main).join(adding::folder_name(&name))
}

/// What a new worktree checks out for this name: the branch if there is one, and a new one otherwise, which begins at a branch of this name at a
/// remote or at what is checked out. With a sentence that says so.
///
/// `chosen` is the branch it was asked for at: of two remotes with a branch of this name it is that one's.
pub(crate) fn checkout(repo: &Repo, name: &BranchName, chosen: Option<&RefName>) -> Result<(Checkout, String), String> {
    checkout_of(&rows(repo), &repo.remotes().into_iter().map(|remote| remote.name).collect::<Vec<_>>(), name, chosen)
}

fn checkout_of(
    rows: &[BranchRow],
    remotes: &[RemoteName],
    name: &BranchName,
    chosen: Option<&RefName>,
) -> Result<(Checkout, String), String> {
    if let Some(row) = rows.iter().find(|row| row.local.as_ref() == Some(name)) {
        return if row.is_current {
            Err("It is checked out here already, and a branch can be in one worktree at a time.".into())
        } else if let Some(folder) = &row.elsewhere {
            Err(format!("The worktree {} has it checked out already.", name_of(folder)))
        } else {
            Ok((Checkout::Branch(name.clone()), format!("The branch {name} is there already and is checked out in it.")))
        };
    }
    let taken: Vec<_> = rows.iter().filter_map(|row| row.local.as_ref()).map(ToString::to_string).collect();
    let name = named(&name.to_string(), &taken, None)?;
    let is_at_remote =
        |row: &&BranchRow| row.local.is_none() && remotes.iter().any(|remote| row.reference.branch_at(remote).as_ref() == Some(&name));
    let at_remote = rows.iter().filter(is_at_remote).find(|row| chosen == Some(&row.reference)).or_else(|| rows.iter().find(is_at_remote));
    let (from, begins) = match at_remote {
        Some(row) => (Revision::Ref(row.reference.clone()), row.name.clone()),
        None => (Revision::Head, "what is checked out now".to_owned()),
    };
    let words = format!("A new branch {name}, from {begins}.");
    Ok((Checkout::New { name, from }, words))
}

/// The name under which a worktree can have this branch: that here, or of one that is only at a remote the one it has there. It is made then.
pub(crate) fn name_for_worktree(repo: &Repo, reference: &str) -> Option<BranchName> {
    let row = row(repo, reference)?;
    name_of_row(&row, &repo.remotes().into_iter().map(|remote| remote.name).collect::<Vec<_>>())
}

fn name_of_row(row: &BranchRow, remotes: &[RemoteName]) -> Option<BranchName> {
    row.local.clone().or_else(|| remotes.iter().find_map(|remote| row.reference.branch_at(remote)))
}

/// How two branches come together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum How {
    Merge,
    Squash,
    Rebase,
}

impl How {
    pub(crate) fn named(name: &str) -> Self {
        match name {
            "squash" => Self::Squash,
            "rebase" => Self::Rebase,
            _ => Self::Merge,
        }
    }

    pub(crate) fn command(self, other: RefName, seen: ObjectId) -> Command {
        match self {
            Self::Merge => Command::Merge { other, seen, kind: MergeKind::Merge },
            Self::Squash => Command::Merge { other, seen, kind: MergeKind::Squash },
            // The commit that was looked at, whatever the branch has got since.
            Self::Rebase => Command::Rebase(Revision::Object(seen)),
        }
    }
}

/// Whether the preview is about something else by now: another branch is checked out here, or the other one has moved or is gone.
pub(crate) fn is_outdated(shown: (&str, &ObjectId), here: &str, tip: Option<&ObjectId>) -> bool {
    shown.0 != here || Some(shown.1) != tip
}

/// What would come of it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Foreseen {
    pub(crate) words: String,
    /// The files that will need the user, or stand in the way.
    pub(crate) files: Vec<String>,
    pub(crate) warns: bool,
    pub(crate) can: bool,
}

/// What a merge or a rebase would do.
pub(crate) fn foresee(how: How, ahead: &Ahead) -> Foreseen {
    let stop = |words: &str, warns| Foreseen { words: words.to_owned(), warns, ..Foreseen::default() };
    let names = |files: &[asya_for_git_model::RepoPath]| files.iter().map(ToString::to_string).collect::<Vec<_>>();
    if ahead.behind == 0 {
        return stop("Up to date already: there is nothing to bring in.", false);
    }
    if ahead.preview == MergePreview::Unrelated {
        return stop("The two have no commit in common, so they can't be joined here.", true);
    }
    if !ahead.in_the_way.is_empty() {
        let words = "These files are not in Git here, and would be written over. Move or commit them first.";
        return Foreseen { files: names(&ahead.in_the_way), ..stop(words, true) };
    }
    let comes = doing::commits(ahead.behind as usize);
    let commits = match how {
        How::Merge => comes,
        How::Squash => format!("{comes} as one"),
        How::Rebase if ahead.ahead == 0 => format!("The branch moves forward by {comes}"),
        How::Rebase => format!("{} made again after {comes} of the other branch", doing::commits(ahead.ahead as usize)),
    };
    let MergePreview::Conflicts { files, .. } = &ahead.preview else {
        return Foreseen { words: format!("{commits}, no conflicts."), can: true, ..Foreseen::default() };
    };
    let will = match (how, files.len()) {
        (_, 0) => "with conflicts".to_owned(),
        // A rebase goes commit by commit, so this is only what is likely.
        (How::Rebase, number) => format!("{} will probably conflict", doing::files(number)),
        (_, number) => format!("{} will conflict", doing::files(number)),
    };
    Foreseen { words: format!("{commits}, {will}."), files: names(files), warns: true, can: true }
}

#[cfg(test)]
mod tests {
    use asya_for_git_model::{ChangeKind, Conflict, ConflictSide, RepoPath, Tracking};

    use super::*;

    fn commit() -> ObjectId {
        ObjectId::parse(&"a".repeat(40)).unwrap()
    }

    fn branch(name: &str) -> BranchName {
        BranchName::new(name).unwrap()
    }

    fn status(head: Head, operation: Option<Operation>) -> Status {
        Status { head, upstream: None, changes: Vec::new(), cut_off: None, operation }
    }

    #[test]
    fn what_was_previewed_is_what_is_done() {
        let (other, seen) = (branch("bow").to_ref(), commit());
        assert_eq!(How::Rebase.command(other.clone(), seen.clone()), Command::Rebase(Revision::Object(seen.clone())));
        let merge = Command::Merge { other: other.clone(), seen: seen.clone(), kind: MergeKind::Merge };
        assert_eq!(How::Merge.command(other, seen.clone()), merge);
        let moved = ObjectId::parse(&"b".repeat(40)).unwrap();
        assert!(!is_outdated(("main", &seen), "main", Some(&seen)));
        assert!(is_outdated(("main", &seen), "main", Some(&moved)), "it has new commits");
        assert!(is_outdated(("main", &seen), "main", None), "it is gone");
        assert!(is_outdated(("main", &seen), "bow", Some(&seen)), "a terminal went to another branch");
    }

    #[test]
    fn the_toolbar_says_what_is_checked_out() {
        let shown = |head| {
            let standing = standing(Some(&status(head, None)), Path::new("/boats/lamp"), Path::new("/boats/lamp"));
            (standing.caption, standing.branch, standing.worktree)
        };
        assert_eq!(shown(Head::Branch(branch("bow"), commit())), ("Current branch", "bow".into(), "Main".into()));
        assert_eq!(shown(Head::Detached(commit())), ("No branch, at commit", "aaaaaaa".into(), "Main".into()));
        assert_eq!(standing(None, Path::new("/boats/other"), Path::new("/boats/lamp")).worktree, "other");
    }

    #[test]
    fn what_waits_names_the_branch_and_the_sides() {
        let operation = |kind| Operation { kind, branch: Some(branch("bow")), other: None, before: None, step: Some((2, 5)) };
        let shown = |kind, head| standing(Some(&status(head, Some(operation(kind)))), Path::new("/a"), Path::new("/a"));
        let rebase = shown(OperationKind::Rebase, Head::Detached(commit()));
        assert_eq!((rebase.title.as_str(), rebase.branch.as_str(), rebase.can_skip), ("Rebasing bow", "bow", true));
        assert!(rebase.text.contains("Step 2 of 5."));
        let merge = shown(OperationKind::Merge, Head::Branch(branch("bow"), commit()));
        assert!(merge.can_go_on && !merge.can_skip && merge.ours == "Keep bow");
        assert!(!shown(OperationKind::Bisect, Head::Detached(commit())).can_go_on);
    }

    #[test]
    fn it_goes_on_once_every_file_is_solved() {
        let change = |name: &str, marks| Change {
            path: RepoPath::new(name).unwrap(),
            from: None,
            kind: ChangeKind::Conflicted,
            tracking: Tracking::Tracked,
            submodule: None,
            staged: false,
            conflict: Some(Conflict { ours: ConflictSide::Modified, theirs: ConflictSide::Modified, marks }),
        };
        let stuck = |changes| {
            let operation = Operation { kind: OperationKind::Merge, branch: None, other: None, before: None, step: None };
            let status = Status { changes, ..status(Head::Branch(branch("bow"), commit()), Some(operation)) };
            standing(Some(&status), Path::new("/a"), Path::new("/a")).stuck
        };
        assert_eq!(stuck(vec![change("a", Some(0)), change("b", Some(0))]), "", "no marks are left");
        assert_eq!(stuck(vec![change("a", Some(0)), change("b", Some(2))]), "1 file still has a conflict");
        assert_eq!(stuck(vec![change("a", None), change("b", Some(1))]), "2 files still have conflicts", "a side has to be chosen");
    }

    #[test]
    fn a_name_is_mended_and_never_taken_twice() {
        let taken = ["main".to_owned(), "bow".to_owned()];
        assert_eq!(named("longer bow", &taken, None), Ok(branch("longer-bow")));
        assert_eq!(named("Bow", &taken, Some("bow")), Ok(branch("Bow")), "its own name in other letters");
        assert!(named("Main", &taken, None).is_err() && named("~", &taken, None).is_err());
        assert_eq!(named(" ", &taken, None), Err(""), "nothing is wrong before something was typed");
    }

    #[test]
    fn a_beginning_is_a_ref_a_commit_or_here() {
        assert_eq!(revision(""), Some(Revision::Head));
        assert_eq!(revision(&"a".repeat(40)), Some(Revision::Object(commit())));
        assert_eq!(revision("refs/heads/bow"), Some(Revision::Ref(branch("bow").to_ref())));
        assert_eq!(revision("--exec=x"), None);
    }

    #[test]
    fn a_new_worktree_takes_the_branch_that_is_there() {
        let row = |reference: &str, folder: Option<&str>| {
            let reference = RefName::new(reference).unwrap();
            BranchRow {
                name: reference.to_string().replace("refs/heads/", "").replace("refs/remotes/", ""),
                local: reference.branch(),
                tip: commit(),
                committed: std::time::SystemTime::UNIX_EPOCH,
                upstream: None,
                is_current: false,
                elsewhere: folder.map(Into::into),
                has_stash: false,
                reference,
            }
        };
        let rows = [row("refs/heads/bow", None), row("refs/heads/mast", Some("/boats/mast")), row("refs/remotes/origin/sail", None)];
        let made = |name: &str| checkout_of(&rows, &[RemoteName::origin()], &branch(name), None).map(|(checkout, _)| checkout);
        assert_eq!(made("bow"), Ok(Checkout::Branch(branch("bow"))));
        assert!(made("mast").unwrap_err().contains("The worktree mast"));
        let sail = RefName::new("refs/remotes/origin/sail").unwrap();
        assert_eq!(made("sail"), Ok(Checkout::New { name: branch("sail"), from: Revision::Ref(sail) }));
        assert_eq!(made("keel"), Ok(Checkout::New { name: branch("keel"), from: Revision::Head }));
        assert!(made("Bow").is_err(), "the same in other letters");
        let name = |row| name_of_row(row, &[RemoteName::origin()]);
        assert_eq!([name(&rows[0]), name(&rows[2])], [Some(branch("bow")), Some(branch("sail"))]);
        assert_eq!(name_of_row(&rows[2], &[]), None);

        // Two remotes have a branch of this name.
        let rows = [row("refs/remotes/origin/sail", None), row("refs/remotes/fork/sail", None), row("refs/remotes/fork/mast", None)];
        let remotes = [RemoteName::origin(), RemoteName::new("fork").unwrap()];
        let from = |name: &str, chosen: Option<&str>| {
            let chosen = chosen.map(|name| RefName::new(name).unwrap());
            match checkout_of(&rows, &remotes, &branch(name), chosen.as_ref()) {
                Ok((Checkout::New { from: Revision::Ref(from), .. }, words)) => (from.to_string(), words),
                Ok((Checkout::New { from, .. }, words)) => (format!("{from:?}"), words),
                other => panic!("{other:?}"),
            }
        };
        let (of_fork, words) = from("sail", Some("refs/remotes/fork/sail"));
        assert_eq!((of_fork.as_str(), words.as_str()), ("refs/remotes/fork/sail", "A new branch sail, from fork/sail."));
        assert_eq!(from("sail", Some("refs/remotes/origin/sail")).0, "refs/remotes/origin/sail");
        assert_eq!(from("sail", None).0, "refs/remotes/origin/sail");
        assert_eq!(from("mast", Some("refs/remotes/fork/sail")).0, "refs/remotes/fork/mast", "another name was typed");
        assert!(from("keel", Some("refs/remotes/fork/sail")).1.ends_with("from what is checked out now."));
    }

    #[test]
    fn of_many_files_the_first_are_named() {
        let all: Vec<_> = (0..12).map(|number| number.to_string()).collect();
        assert_eq!((some(&all).len(), some(&all)[10].as_str(), some(&all[..10]).len()), (11, "and 2 more", 10));
    }

    #[test]
    fn a_worktree_goes_beside_the_main_one() {
        assert_eq!(worktree_folder(Path::new("/boats/lamp"), "mara/longer bow"), Path::new("/boats/lamp-mara-longer-bow"));
    }

    #[test]
    fn what_will_happen_is_said_before() {
        let ahead = |ahead, behind, preview| Ahead { ahead, behind, preview, in_the_way: Vec::new() };
        let clean = || MergePreview::Clean(commit());
        let conflict = || MergePreview::Conflicts { tree: commit(), files: vec![RepoPath::new("hull.txt").unwrap()] };
        let words = |how, ahead: &Ahead| (foresee(how, ahead).words, foresee(how, ahead).can);
        assert_eq!(words(How::Merge, &ahead(1, 3, clean())), ("3 commits, no conflicts.".into(), true));
        assert_eq!(words(How::Squash, &ahead(1, 3, conflict())), ("3 commits as one, 1 file will conflict.".into(), true));
        assert_eq!(words(How::Rebase, &ahead(0, 1, clean())), ("The branch moves forward by 1 commit, no conflicts.".into(), true));
        assert!(words(How::Rebase, &ahead(2, 1, conflict())).0.contains("probably"));
        assert!(!words(How::Merge, &ahead(4, 0, clean())).1 && !words(How::Merge, &ahead(4, 1, MergePreview::Unrelated)).1);
        let stands = Ahead { in_the_way: vec![RepoPath::new("keel").unwrap()], ..ahead(0, 1, clean()) };
        assert_eq!((foresee(How::Merge, &stands).can, foresee(How::Merge, &stands).files), (false, vec!["keel".to_owned()]));
    }
}
