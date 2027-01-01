//! What can be brought back: what was done here last, and what the engine kept of it. Something done can be taken back in one step as long as nothing newer
//! came after it. Otherwise its commits and files can be looked at, and come back beside what is there: a commit as a new branch, a file as a copy under a
//! name that is free. Nothing here takes the place of anything.

use std::{
    collections::HashSet,
    fs::{self, OpenOptions},
    io::{self, ErrorKind, Write as _},
    path::{Path, PathBuf},
    time::SystemTime,
};

use asya_for_git_core::{Command, Compared, FileChange, HistoryOf, Repo, Takes, Undo, UndoState, Wanted};
use asya_for_git_model::{ChangeKind, Commit, Failure, FailureKind, ObjectId, RefName, Revision};

use crate::{
    doing,
    items::{Item, Thing},
    shown,
};

/// So many commits are shown of each place. A branch brings back all of them.
const COMMITS: usize = 50;
/// What the commits of the engine say that only hold files (`crates/git/src/operation/keep.rs`).
const FILES: &str = "asya-for-git: files that are kept";
/// How the content of a file begins that lies in Git LFS.
const POINTER: &[u8] = b"version https://git-lfs.github.com/spec/";
const LINK: u32 = 0o120_000;
const SUBMODULE: u32 = 0o160_000;

/// A file as it was, and the comparison that has it on its new side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct KeptFile {
    at: Compared,
    change: FileChange,
}

impl KeptFile {
    /// What no other one has: the same file can be kept in several versions.
    pub(crate) fn key(&self) -> String {
        format!("{}:{}", self.change.new.as_ref().map(ToString::to_string).unwrap_or_default(), self.change.path)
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
    let has_kept = undo.before.is_some() || !undo.kept.is_empty();
    let traits = [(undo.state == UndoState::Ready, "back"), (has_kept, "kept")];
    Item {
        group: "",
        name: title(undo.takes, undo.reference.as_ref()),
        note: format!("{} · {state}", doing::ago(age)),
        glyph: "stash",
        is_current: false,
        ahead: 0,
        behind: 0,
        traits: traits.into_iter().filter(|(has, _)| *has).map(|(_, word)| word).collect(),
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

/// What was kept of the operation with this number: its commits that are not in what is checked out, then its files. And whether there is more than that.
pub(crate) async fn contents(repo: &Repo, number: &str) -> Result<(Vec<Item>, bool), Failure> {
    let missing = || Failure::new(FailureKind::NotFound);
    let number: u64 = number.parse().map_err(|_| missing())?;
    let undo = repo.undos().await?.into_iter().find(|undo| undo.number == number).ok_or_else(missing)?;
    let head = repo.status().and_then(|status| status.head.commit().cloned());
    let (mut commits, mut files, mut is_partial) = (Vec::new(), Vec::new(), false);
    let mut seen = HashSet::new();
    for id in undo.before.iter().chain(&undo.kept).filter(|id| seen.insert(*id)) {
        is_partial |= look_at(repo, id, head.as_ref(), &mut commits, &mut files).await?;
    }
    Ok((rows(commits, files), is_partial))
}

/// Each commit and each version of a file once.
fn rows(commits: Vec<Commit>, files: Vec<KeptFile>) -> Vec<Item> {
    let mut seen = HashSet::new();
    let commits = commits.into_iter().map(of_commit);
    commits.chain(files.into_iter().filter_map(of_file)).filter(|item| seen.insert(item.id())).collect()
}

/// Takes what one of the kept objects has. It is a commit, or a tree with files. The answer says whether some of it is left out.
async fn look_at(
    repo: &Repo,
    id: &ObjectId,
    head: Option<&ObjectId>,
    commits: &mut Vec<Commit>,
    files: &mut Vec<KeptFile>,
) -> Result<bool, Failure> {
    let it = Revision::Object(id.clone());
    let lost = match head {
        Some(head) => Revision::Range(Box::new(Revision::Object(head.clone())), Box::new(it.clone())),
        None => it.clone(),
    };
    // Git passes over a tree here.
    let history = repo.history(&HistoryOf::Of(lost)).await?;
    for row in repo.commits(&history, 0, COMMITS).await? {
        if holds_files(&row.commit) {
            take_files(repo, Compared::Commit(row.commit.id), files).await?;
        } else {
            commits.push(row.commit);
        }
    }
    if history.count() > 0 {
        return Ok(history.count() > COMMITS);
    }
    // Without a commit there is nothing to compare a tree with.
    let Some(head) = head else { return Ok(true) };
    // A commit that is in the branch already is not lost, and everything else is a tree.
    if repo.history(&HistoryOf::Of(it.clone())).await?.count() == 0 {
        take_files(repo, Compared::Between(Revision::Object(head.clone()), it), files).await?;
    }
    Ok(false)
}

async fn take_files(repo: &Repo, at: Compared, files: &mut Vec<KeptFile>) -> Result<(), Failure> {
    let found = repo.files(&at).await?;
    files.extend(found.into_iter().map(|change| KeptFile { at: at.clone(), change }));
    Ok(())
}

fn holds_files(commit: &Commit) -> bool {
    commit.parents.is_empty() && commit.summary == FILES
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

/// None for what is no content: a file that was not there, and a submodule, which is a commit of another repository.
fn of_file(file: KeptFile) -> Option<Item> {
    let mode = file.change.modes.1.filter(|mode| *mode != SUBMODULE)?;
    if file.change.kind == ChangeKind::Deleted || file.change.new.is_none() {
        return None;
    }
    let is_link = mode == LINK;
    let lines = match (&file.at, file.change.lines) {
        _ if is_link => "a link".to_owned(),
        (_, None) => "not text".to_owned(),
        (Compared::Commit(_), Some((all, _))) => lines_of(all),
        (_, Some((more, less))) => format!("{} more and {less} less than in the last commit", lines_of(more)),
    };
    Some(Item {
        group: "Files as they were",
        name: file.change.path.to_string(),
        note: lines,
        glyph: "state-modified",
        is_current: false,
        ahead: 0,
        behind: 0,
        traits: if is_link { Vec::new() } else { vec!["save"] },
        thing: Thing::KeptFile(Box::new(file)),
    })
}

fn lines_of(number: u32) -> String {
    format!("{number} {}", if number == 1 { "line" } else { "lines" })
}

/// Takes an operation back, if that is possible at all. What came of it is told in the window.
pub(crate) fn take_back(repo: Repo, undo: &Undo) {
    if undo.state == UndoState::Ready {
        doing::run_in(repo, Command::TakeBack(undo.number));
    }
}

/// Writes the file as it was into this folder, under its own name or the next one that is free. Gives where, or a sentence on why not.
pub(crate) async fn save(repo: Repo, file: KeptFile, folder: PathBuf) -> Result<PathBuf, String> {
    // It is read for pictures in the core, and is good for every file up to its limit.
    let sides = repo.pictures(&file.at, &Wanted::from(&file.change)).await.map_err(|failure| failure.to_string())?;
    let bytes = sides.new.ok_or("It is too large to be saved from here.")?;
    if bytes.starts_with(POINTER) {
        return Err("Its content lies in Git LFS, and can't be saved from here.".to_owned());
    }
    let name = name_of_copy(&file.change.path.file_name());
    let written = tokio::task::spawn_blocking(move || write(&folder, &name, &bytes)).await;
    written.map_err(|error| error.to_string())?.map_err(|error| match error.kind() {
        ErrorKind::NotFound | ErrorKind::NotADirectory => "There is no such folder.".to_owned(),
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => "Nothing can be written into this folder.".to_owned(),
        ErrorKind::StorageFull => "The disk is full.".to_owned(),
        _ => format!("It was not saved: {error}."),
    })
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

/// Only into a file that was not there, which the system decides in one step.
fn write(folder: &Path, name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    for name in names(name) {
        let place = folder.join(name);
        let mut file = match OpenOptions::new().write(true).create_new(true).open(&place) {
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            opened => opened?,
        };
        if let Err(error) = file.write_all(bytes).and_then(|()| file.sync_all()) {
            drop(file);
            // Half a file would look like a whole one. It is ours: it was not there before.
            let _ = fs::remove_file(&place);
            return Err(error);
        }
        return Ok(place);
    }
    Err(ErrorKind::AlreadyExists.into())
}

#[cfg(test)]
mod tests {
    use asya_for_git_model::{Person, RepoPath, Signature};

    use super::*;

    fn id(letter: char) -> ObjectId {
        ObjectId::parse(&letter.to_string().repeat(40)).unwrap()
    }

    fn undo(takes: Takes, state: UndoState) -> Undo {
        let reference = RefName::new("refs/heads/bow").ok();
        Undo { number: 7, takes, state, made: SystemTime::now(), reference, before: None, after: None, kept: Vec::new() }
    }

    fn commit(summary: &str, letter: char, parents: Vec<ObjectId>) -> Commit {
        let person = Person { name: "Mara".into(), email: "mara@boats.example".into() };
        let author = Signature { person, time: SystemTime::now(), offset: 0 };
        let (committer, co_authors) = (author.clone(), Vec::new());
        Commit { id: id(letter), parents, summary: summary.into(), body: String::new(), author, committer, co_authors, tags: Vec::new() }
    }

    fn file(path: &str, mode: u32, letter: char) -> KeptFile {
        let change = FileChange {
            path: RepoPath::new(path).unwrap(),
            from: None,
            kind: ChangeKind::Added,
            modes: (None, Some(mode)),
            old: None,
            new: Some(id(letter)),
            lines: Some((1, 0)),
        };
        KeptFile { at: Compared::Commit(id('e')), change }
    }

    #[test]
    fn an_operation_says_what_it_was_and_what_is_possible() {
        let merge = of_undo(undo(Takes::Merge, UndoState::Ready));
        assert_eq!((merge.name.as_str(), merge.note.as_str()), ("Merged on bow", "just now · can be taken back"));
        assert_eq!(merge.traits, ["back"]);
        let push = of_undo(Undo { kept: vec![id('a')], reference: None, ..undo(Takes::ForcePush, UndoState::OnlyKept) });
        assert_eq!((push.name.as_str(), push.traits), ("Force pushed", vec!["kept"]));
        assert_eq!(of_undo(undo(Takes::DeleteBranch, UndoState::Ready)).name, "Deleted bow");
        assert!(of_undo(undo(Takes::Solve, UndoState::Ready)).note.ends_with("what was solved last first"));
        assert!(of_undo(undo(Takes::Rebase, UndoState::Unfinished)).traits.is_empty(), "what still waits is not taken back here");
    }

    #[test]
    fn commits_come_first_and_nothing_comes_twice() {
        let all = rows(
            vec![commit("A longer bow", 'a', vec![id('b')]), commit("A longer bow", 'a', vec![id('b')])],
            vec![file("bow.txt", 0o100_644, 'c'), file("bow.txt", 0o100_644, 'd'), file("bow.txt", 0o100_644, 'c')],
        );
        assert_eq!(
            all.iter().map(|item| (item.group, item.traits.as_slice())).collect::<Vec<_>>(),
            [("Commits", ["commit"].as_slice()), ("Files as they were", ["save"].as_slice()), ("Files as they were", ["save"].as_slice()),]
        );
        assert_eq!((all[0].note.as_str(), all[1].note.as_str()), ("aaaaaaa · Mara · just now", "1 line"));
    }

    #[test]
    fn only_contents_are_saved() {
        assert!(of_file(file("bow", LINK, 'c')).unwrap().traits.is_empty(), "where a link leads is no content");
        assert_eq!(of_file(file("bow", SUBMODULE, 'c')), None);
        let gone = file("bow", 0o100_644, 'c');
        let change = FileChange { kind: ChangeKind::Deleted, new: None, modes: (Some(0o100_644), None), ..gone.change.clone() };
        assert_eq!(of_file(KeptFile { change, ..gone }), None);
    }

    #[test]
    fn a_commit_of_the_engine_is_shown_as_its_files() {
        assert!(holds_files(&commit(FILES, 'a', Vec::new())));
        assert!(!holds_files(&commit(FILES, 'a', vec![id('b')])) && !holds_files(&commit("A longer bow", 'a', Vec::new())));
        let engine = include_str!("../../crates/git/src/operation/keep.rs");
        assert!(engine.contains(&format!("\"{FILES}\\n\"")), "the engine calls them otherwise now");
    }

    #[test]
    fn a_copy_never_takes_the_place_of_anything() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("bow.txt"), "mine").unwrap();
        let first = write(folder.path(), "bow.txt", b"kept").unwrap();
        let second = write(folder.path(), "bow.txt", b"kept").unwrap();
        assert_eq!([first, second], [folder.path().join("bow (kept).txt"), folder.path().join("bow (kept 2).txt")]);
        assert_eq!(fs::read(folder.path().join("bow.txt")).unwrap(), b"mine");
        assert_eq!(write(folder.path(), "mast", b"kept").unwrap(), folder.path().join("mast"));
        assert!(write(&folder.path().join("none"), "mast", b"kept").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_copy_does_not_go_through_a_link() {
        let folder = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(folder.path().join("elsewhere"), folder.path().join("bow")).unwrap();
        assert_eq!(write(folder.path(), "bow", b"kept").unwrap(), folder.path().join("bow (kept)"));
        assert!(!folder.path().join("elsewhere").exists());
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
