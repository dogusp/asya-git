//! What can be brought back: what was done here last, and what the engine kept of it. Something done can be taken back in one step as long as nothing newer
//! came after it. Otherwise its commits and files can be looked at, and come back beside what is there: a commit as a new branch, a file as a copy under a
//! name that is free. Nothing here takes the place of anything.

use std::{
    future::Future,
    path::{Path, PathBuf},
    time::SystemTime,
};

use asya_for_git_core::{Command, KeptFile, KeptFrom, KeptKind, KeptWork, Repo, Takes, Undo, UndoState};
use asya_for_git_model::{Commit, Failure, FailureKind, RefName};

use crate::{
    diff::size,
    doing,
    items::{Item, Thing},
    shown, signing,
};

/// A file as it was, and the number of the operation it was kept for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OfOperation {
    number: u64,
    file: KeptFile,
}

impl OfOperation {
    /// What no other one has: the same file can be kept in several versions, and the same content as a file and as a program.
    pub(crate) fn key(&self) -> String {
        format!("{}:{:?}:{}", self.file.object, self.file.kind, self.file.path)
    }
}

/// What was done last, the newest first.
pub(crate) async fn operations(repo: &Repo) -> Result<Vec<Item>, Failure> {
    Ok(repo.undos().await?.into_iter().map(of_undo).collect())
}

fn of_undo(undo: Undo) -> Item {
    let age = SystemTime::now().duration_since(undo.made).unwrap_or_default();
    let state = match (undo.state, undo.takes) {
        (UndoState::Ready, Takes::Solve) => "can be taken back, what was solved last first",
        (UndoState::Ready, _) => "can be taken back",
        (UndoState::Unfinished, _) => "not finished",
        (UndoState::OnlyKept, _) => "what was there before is kept",
    };
    Item {
        group: "",
        name: title(undo.takes, undo.reference.as_ref()),
        note: format!("{} · {state}", doing::ago(age)),
        glyph: "stash",
        is_current: false,
        ahead: 0,
        behind: 0,
        traits: if undo.state == UndoState::Ready { vec!["back"] } else { Vec::new() },
        thing: Thing::Operation(Box::new(undo)),
    }
}

/// What was done, and where.
fn title(takes: Takes, reference: Option<&RefName>) -> String {
    let whole = reference.map(ToString::to_string);
    let name =
        whole.as_deref().map(|whole| whole.strip_prefix("refs/heads/").or_else(|| whole.strip_prefix("refs/tags/")).unwrap_or(whole));
    let what = match takes {
        Takes::DeleteBranch => return name.map_or_else(|| "Deleted a branch".to_owned(), |name| format!("Deleted {name}")),
        Takes::DeleteTag => return name.map_or_else(|| "Deleted a tag".to_owned(), |name| format!("Deleted the tag {name}")),
        Takes::Commit => "Committed",
        Takes::Amend => "Changed the last commit",
        Takes::Undo => "Took something back",
        Takes::Merge => "Merged",
        Takes::SquashMerge => "Squashed and merged",
        Takes::Pull => "Pulled",
        Takes::Rebase => "Rebased",
        Takes::Rewrite => "Changed commits",
        Takes::CherryPick => "Cherry-picked",
        Takes::Revert => "Reverted commits",
        Takes::Reset => "Reset",
        Takes::Discard => "Discarded changes",
        Takes::Unstage => "Took files out of the index",
        Takes::DropStash => "Changed what was put aside",
        Takes::RemoveRemote => "Removed a remote",
        Takes::ForcePush => "Force pushed",
        Takes::RemoveWorktree => "Deleted a worktree",
        Takes::Abort => "Gave up",
        Takes::Solve => "Solved conflicts",
    };
    name.map_or_else(|| what.to_owned(), |name| format!("{what} on {name}"))
}

/// What was kept of the operation with this number: its commits that are on no branch any more, then its files. And whether there is more than that.
pub(crate) async fn contents(repo: &Repo, number: &str) -> Result<(Vec<Item>, bool), Failure> {
    let number: u64 = number.parse().map_err(|_| Failure::new(FailureKind::NotFound))?;
    Ok(rows(number, repo.kept(number).await?))
}

fn rows(number: u64, KeptWork { commits, more_commits, files, more_files }: KeptWork) -> (Vec<Item>, bool) {
    let files = files.into_iter().map(|file| of_file(OfOperation { number, file }));
    (commits.into_iter().map(of_commit).chain(files).collect(), more_commits || more_files)
}

fn of_commit(commit: Commit) -> Item {
    let age = SystemTime::now().duration_since(commit.author.time).unwrap_or_default();
    Item {
        group: "Commits",
        name: shown::line(&commit.summary),
        note: format!("{} · {} · {}", commit.id.short(), shown::line(&commit.author.person.name), doing::ago(age)),
        glyph: "branch",
        is_current: false,
        ahead: 0,
        behind: 0,
        traits: vec!["commit"],
        thing: Thing::KeptCommit(commit.id),
    }
}

fn of_file(kept: OfOperation) -> Item {
    let file = &kept.file;
    let what = match file.kind {
        KeptKind::File => None,
        KeptKind::Executable => Some("a program".to_owned()),
        KeptKind::Link => Some("a link".to_owned()),
        KeptKind::Submodule => Some(format!("a submodule at the commit {}", file.object.short())),
    };
    let size = file.size.filter(|_| file.kind != KeptKind::Link).map(size);
    Item {
        group: "Files as they were",
        name: file.path.to_string(),
        note: [Some(belongs(file.of).to_owned()), what, size].into_iter().flatten().collect::<Vec<_>>().join(" · "),
        glyph: "state-modified",
        is_current: false,
        ahead: 0,
        behind: 0,
        // A submodule is a repository of its own, and no file.
        traits: if file.kind == KeptKind::Submodule { Vec::new() } else { vec!["save"] },
        thing: Thing::KeptFile(Box::new(kept)),
    }
}

/// What a file belongs to.
const fn belongs(of: KeptFrom) -> &'static str {
    match of {
        KeptFrom::Staged => "as it was staged",
        KeptFrom::Solving => "before its conflict was solved",
        KeptFrom::GivingUp => "before it was given up",
        KeptFrom::Discarding => "before it was discarded",
        KeptFrom::Stashed => "from stashed changes",
        KeptFrom::PutAway => "put away by a reset",
        KeptFrom::Worktree => "staged in the deleted worktree",
    }
}

/// Takes an operation back, if that is possible at all. What came of it is told in the window.
pub(crate) fn take_back(repo: Repo, undo: &Undo) {
    if undo.state == UndoState::Ready {
        doing::run_in(repo, Command::TakeBack(undo.number));
    }
}

/// Writes the file as it was into this folder, under its own name or the next one that is free. Gives where, or a sentence on why not. If this is dropped,
/// nothing of the file stays.
pub(crate) async fn save(repo: Repo, kept: OfOperation, folder: PathBuf) -> Result<PathBuf, String> {
    let looked = folder.clone();
    if !tokio::task::spawn_blocking(move || looked.is_dir()).await.unwrap_or_default() {
        return Err("There is no such folder.".to_owned());
    }
    let (repo, kept) = (&repo, &kept);
    let put = |place: PathBuf| async move { repo.save_kept(kept.number, &kept.file, &place).await };
    under_free_name(&folder, &name_of_copy(&kept.file.path.file_name()), put).await.map_err(|failure| not_saved(&failure))
}

fn not_saved(failure: &Failure) -> String {
    match failure.kind {
        FailureKind::LargeFileMissing(_) => format!("{failure} Only the note that Git LFS keeps in its place is here."),
        FailureKind::Unknown => signing::sentence(failure),
        _ => failure.to_string(),
    }
}

/// `put` writes to a place only if nothing is there; then the next name is tried.
async fn under_free_name<F>(folder: &Path, name: &str, put: impl Fn(PathBuf) -> F) -> Result<PathBuf, Failure>
where
    F: Future<Output = Result<(), Failure>>,
{
    for name in names(name) {
        let place = folder.join(name);
        match put(place.clone()).await {
            Err(Failure { kind: FailureKind::Exists(_), .. }) => {}
            answer => return answer.map(|()| place),
        }
    }
    Err(Failure::new(FailureKind::Exists(name.to_owned())))
}

/// The name as every system takes it. Somebody else chose it: on Windows one with a colon or the name of a device is no file.
fn name_of_copy(name: &str) -> String {
    let plain = |c: char| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '_' } else { c };
    let name: String = name.chars().map(plain).collect();
    let name = name.trim_end_matches(['.', ' ']);
    let stem = name.split('.').next().unwrap_or_default().trim_end().to_uppercase();
    let is_numbered =
        |device: &str| stem.strip_prefix(device).is_some_and(|rest| rest.chars().count() == 1 && !rest.starts_with(char::is_alphabetic));
    let is_device = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&stem.as_str()) || is_numbered("COM") || is_numbered("LPT");
    if is_device || name.is_empty() { format!("_{name}") } else { name.to_owned() }
}

/// The first is its own name, then "bow (kept).txt", "bow (kept 2).txt".
fn names(name: &str) -> impl Iterator<Item = String> + '_ {
    let path = Path::new(name);
    let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let ending = path.extension().map(|ending| format!(".{}", ending.to_string_lossy())).unwrap_or_default();
    (0..1000).map(move |number| match number {
        0 => name.to_owned(),
        1 => format!("{stem} (kept){ending}"),
        _ => format!("{stem} (kept {number}){ending}"),
    })
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, collections::HashSet};

    use asya_for_git_model::{ObjectId, Person, RepoPath, Signature};

    use super::*;

    fn id(letter: char) -> ObjectId {
        ObjectId::parse(&letter.to_string().repeat(40)).unwrap()
    }

    fn undo(takes: Takes, state: UndoState) -> Undo {
        let reference = RefName::new("refs/heads/bow").ok();
        Undo { number: 7, takes, state, made: SystemTime::now(), reference, before: None, after: None, kept: Vec::new() }
    }

    fn commit(summary: &str, letter: char) -> Commit {
        let person = Person { name: "Mara".into(), email: "mara@boats.example".into() };
        let author = Signature { person, time: SystemTime::now(), offset: 0 };
        let (committer, co_authors) = (author.clone(), Vec::new());
        Commit {
            id: id(letter),
            parents: Vec::new(),
            summary: summary.into(),
            body: String::new(),
            author,
            committer,
            co_authors,
            tags: Vec::new(),
        }
    }

    fn file(of: KeptFrom, kind: KeptKind, size: Option<u64>) -> KeptFile {
        KeptFile { path: RepoPath::new("hull/bow.txt").unwrap(), of, kind, size, object: id('c') }
    }

    #[test]
    fn an_operation_says_what_it_was_and_what_is_possible() {
        let merge = of_undo(undo(Takes::Merge, UndoState::Ready));
        assert_eq!((merge.name.as_str(), merge.note.as_str()), ("Merged on bow", "just now · can be taken back"));
        assert_eq!(merge.traits, ["back"]);
        let push = of_undo(Undo { reference: None, ..undo(Takes::ForcePush, UndoState::OnlyKept) });
        assert_eq!((push.name.as_str(), push.traits), ("Force pushed", Vec::new()));
        assert_eq!(of_undo(undo(Takes::DeleteBranch, UndoState::Ready)).name, "Deleted bow");
        assert!(of_undo(undo(Takes::Solve, UndoState::Ready)).note.ends_with("what was solved last first"));
        assert!(of_undo(undo(Takes::Rebase, UndoState::Unfinished)).traits.is_empty(), "what still waits is not taken back here");
    }

    #[test]
    fn commits_come_first_and_each_file_says_what_it_belongs_to() {
        let files = vec![
            file(KeptFrom::Solving, KeptKind::File, Some(1536)),
            file(KeptFrom::Staged, KeptKind::Executable, None),
            file(KeptFrom::Staged, KeptKind::Link, Some(4)),
            file(KeptFrom::Worktree, KeptKind::Submodule, None),
        ];
        let work = KeptWork { commits: vec![commit("A longer bow", 'a')], more_commits: false, files, more_files: false };
        let (all, is_partial) = rows(7, work);
        assert!(!is_partial);
        assert_eq!(
            all.iter().map(|item| (item.note.as_str(), item.traits.as_slice())).collect::<Vec<_>>(),
            [
                ("aaaaaaa · Mara · just now", ["commit"].as_slice()),
                ("before its conflict was solved · 1.5 KB", ["save"].as_slice()),
                ("as it was staged · a program", ["save"].as_slice()),
                ("as it was staged · a link", ["save"].as_slice()),
                ("staged in the deleted worktree · a submodule at the commit ccccccc", [].as_slice()),
            ]
        );
        assert_eq!(all.iter().map(Item::id).collect::<HashSet<_>>().len(), all.len(), "one content, in several ways");
    }

    #[test]
    fn it_says_when_there_is_more() {
        for (more_commits, more_files) in [(true, false), (false, true)] {
            assert!(rows(7, KeptWork { more_commits, more_files, ..KeptWork::default() }).1);
        }
    }

    #[tokio::test]
    async fn a_copy_gets_the_next_name_that_is_free() {
        let (folder, tried) = (Path::new("/boats"), RefCell::new(Vec::new()));
        let put = |place: PathBuf| {
            let is_free = tried.borrow().len() == 2;
            tried.borrow_mut().push(place);
            async move { if is_free { Ok(()) } else { Err(Failure::new(FailureKind::Exists("bow.txt".into()))) } }
        };
        assert_eq!(under_free_name(folder, "bow.txt", put).await, Ok(folder.join("bow (kept 2).txt")));
        assert_eq!(tried.into_inner(), ["bow.txt", "bow (kept).txt", "bow (kept 2).txt"].map(|name| folder.join(name)));
    }

    #[tokio::test]
    async fn another_failure_tries_no_other_name() {
        let tried = RefCell::new(0);
        let put = |_| {
            *tried.borrow_mut() += 1;
            async { Err(Failure::new(FailureKind::DiskFull)) }
        };
        assert_eq!(under_free_name(Path::new("/boats"), "bow.txt", put).await, Err(Failure::new(FailureKind::DiskFull)));
        assert_eq!(tried.into_inner(), 1);
    }

    #[test]
    fn why_it_was_not_saved_is_said() {
        let film = RepoPath::new("film").unwrap();
        assert!(
            not_saved(&Failure::new(FailureKind::LargeFileMissing(film)))
                .ends_with("Only the note that Git LFS keeps in its place is here.")
        );
        let link = Failure::with_details(FailureKind::Unknown, "links are not made on Windows; this one leads to mast");
        assert_eq!(not_saved(&link), "Links are not made on Windows; this one leads to mast.");
        assert_eq!(not_saved(&Failure::new(FailureKind::DiskFull)), "The disk is full.");
    }

    #[test]
    fn a_name_is_one_on_every_system() {
        assert_eq!(
            ["bow.txt", "a:b", "nul.txt", "COM1", "common", "bow. "].map(name_of_copy),
            ["bow.txt", "a_b", "_nul.txt", "_COM1", "common", "bow"]
        );
        assert_eq!(name_of_copy("..."), "_");
        assert_eq!(names(".gitignore").nth(1).unwrap(), ".gitignore (kept)");
    }
}
