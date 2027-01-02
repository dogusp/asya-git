//! What git says when something fails, as one of the kinds the interface knows.
//!
//! Git has few exit codes, so its words are read: those of `LC_MESSAGES=C`, which every run has. Each phrase was looked up in the program (2.98); where
//! 2.39 says it otherwise, both stand here. What is not known stays `Unknown` with the whole text; nothing is guessed.

mod remote;
mod secrets;
mod words;

use std::{
    io,
    path::{Path, PathBuf},
};

use asya_for_git_model::{BranchName, Failure, FailureKind, RepoPath};

use crate::bytes;

pub use secrets::without_secrets;
use words::{after, between, indented_after, last_line_with, quoted};

/// What a run that failed left behind.
pub(crate) struct Said<'a> {
    pub(crate) stdout: &'a [u8],
    pub(crate) stderr: &'a [u8],
    /// Where it ran.
    pub(crate) folder: &'a Path,
    /// The folders of the repository where git keeps its own files; none while it is still looked for.
    pub(crate) git_dirs: &'a [PathBuf],
}

/// What the system says about a file or folder of this computer.
pub(crate) fn of_system(place: &Path, error: &io::Error) -> Failure {
    let kind = match error.kind() {
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => FailureKind::AccessDenied(place.to_path_buf()),
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => FailureKind::DiskFull,
        _ => FailureKind::Unknown,
    };
    Failure::with_details(kind, format!("{}: {error}", place.display()))
}

/// Only so much of the answer is searched: what matters stands at its end.
const SEARCHED: usize = 256 * 1024;

/// The kind of a failure, with everything git said as its details.
pub(crate) fn explain(said: &Said<'_>) -> Failure {
    let answer = &said.stdout[said.stdout.len().saturating_sub(SEARCHED)..];
    let text = format!("{}\n{}", String::from_utf8_lossy(said.stderr), String::from_utf8_lossy(answer));
    let details = without_secrets(text.trim());
    let kind = kind(&details, said);
    Failure::with_details(kind, details)
}

/// A clone left out some contents ([`Layout::partial`](crate::Layout::partial)). Reading never fetches them by itself: that takes time and a sign-in,
/// so it is offered to the user.
fn is_missing(text: &str) -> bool {
    text.contains("lazy fetching disabled")
        || text.lines().any(|line| line.contains("could not fetch ") && line.contains(" from promisor remote"))
}

fn kind(text: &str, said: &Said<'_>) -> FailureKind {
    // What the other side says stands behind `remote:`. It could name a file or folder of this computer that the user is then offered to delete or to
    // trust, so only what is about the other side is read from it. The words of an SSH server have no such mark: whatever leads to a file is
    // compared with this repository too.
    let here = of_this_computer(text);
    if is_missing(&here) {
        return FailureKind::ContentMissing;
    }
    let first = [disk, identity, signing, large_files];
    let then = [state, hook, names, access];
    let found = owner(&here, said)
        .or_else(|| lock(&here, said))
        .or_else(|| first.iter().find_map(|find| find(&here)))
        .or_else(|| remote::kind(text, &here))
        .or_else(|| then.iter().find_map(|find| find(&here)));
    match found {
        Some(kind) => kind,
        None if here.contains("not a git repository") => FailureKind::RepositoryGone(said.folder.to_path_buf()),
        None => FailureKind::Unknown,
    }
}

/// What was said without the words of the other side, as far as git marks them: behind `remote:`, also right after git's own progress, which ends without
/// a new line, and in the last words of a server that gives up, which can have several lines.
fn of_this_computer(text: &str) -> String {
    text.lines()
        .flat_map(|line| line.split('\r'))
        .take_while(|line| !line.starts_with("fatal: remote error: "))
        .filter(|line| !line.trim_start().starts_with("remote:"))
        .flat_map(|line| [line, "\n"])
        .collect()
}

fn disk(text: &str) -> Option<FailureKind> {
    ["No space left on device", "Disk quota exceeded", "not enough space on the disk"]
        .iter()
        .any(|words| text.contains(words))
        .then_some(FailureKind::DiskFull)
}

/// Only the repository that was opened: agreeing makes git trust the folder.
fn owner(text: &str, said: &Said<'_>) -> Option<FailureKind> {
    let named = between(text, "detected dubious ownership in repository at '", "'")?;
    let (folder, wanted) = (bytes::real(Path::new(named)), bytes::real(said.folder));
    let is_it = if said.git_dirs.is_empty() {
        // It is looked for from this folder upwards.
        wanted.starts_with(&folder)
    } else {
        folder == wanted || said.git_dirs.iter().any(|git_dir| folder == bytes::real(git_dir))
    };
    is_it.then(|| FailureKind::OwnedByOther(named.into()))
}

/// Only locks of git in this repository: the user is offered to delete the file.
fn lock(text: &str, said: &Said<'_>) -> Option<FailureKind> {
    text.lines().find_map(|line| {
        let named = between(line, "Unable to create '", "': File exists")
            .map(PathBuf::from)
            .or_else(|| Some(format!("{}.lock", between(line, "could not lock config file ", ": File exists")?).into()))?;
        let file = said.folder.join(named);
        let folder = dunce::canonicalize(file.parent()?).ok()?;
        let is_lock = file.extension().is_some_and(|ending| ending == "lock");
        let is_ours = said.git_dirs.iter().any(|git_dir| folder.starts_with(bytes::real(git_dir)));
        (is_lock && is_ours).then_some(FailureKind::Locked(file))
    })
}

fn identity(text: &str) -> Option<FailureKind> {
    ["Please tell me who you are", "empty ident name", "unable to auto-detect email address", "and auto-detection is disabled"]
        .iter()
        .any(|words| text.contains(words))
        .then_some(FailureKind::NoIdentity)
}

fn signing(text: &str) -> Option<FailureKind> {
    [
        "gpg failed to sign the data",
        "failed to sign commit object",
        "failed to sign tag object",
        "failed to sign the push certificate",
        "user.signingkey needs to be",
        "user.signingKey needs to be",
        "gpg.ssh.defaultKeyCommand failed",
        "ssh-keygen -Y sign is needed",
        "failed reading ssh signing data buffer",
    ]
    .iter()
    .any(|words| text.contains(words))
    .then_some(FailureKind::Signing)
}

fn large_files(text: &str) -> Option<FailureKind> {
    let missing = text.lines().any(|line| {
        line.contains("git-lfs") && (line.contains("not found") || line.contains("No such file"))
            || line.contains("'lfs' is not a git command")
    });
    missing.then_some(FailureKind::LfsMissing)
}

/// The state of the working tree stands in the way.
fn state(text: &str) -> Option<FailureKind> {
    let overwritten = ["would be overwritten by ", "would lose untracked files in "];
    if overwritten.iter().any(|words| text.contains(words)) {
        let mut files: Vec<RepoPath> = overwritten.iter().flat_map(|words| indented_after(text, words)).filter_map(path).collect();
        if let Some(file) = between(text, "Updating '", "' would lose untracked").and_then(path) {
            files.push(file);
        }
        files.dedup();
        return Some(FailureKind::WouldOverwrite(files));
    }
    if let Some(file) = between(text, "Entry '", "' not uptodate") {
        return Some(FailureKind::WouldOverwrite(path(file).into_iter().collect()));
    }
    if [": You have unstaged changes", ": Your index contains uncommitted changes", "You have uncommitted changes in your working tree"]
        .iter()
        .any(|words| text.contains(words))
    {
        return Some(FailureKind::WouldOverwrite(Vec::new()));
    }
    let stopped = [
        "CONFLICT (",
        "Automatic merge failed",
        "because you have unmerged files",
        "need to resolve your current index first",
        ": needs merge",
        "error: could not apply ",
        "error: could not revert ",
    ];
    if stopped.iter().any(|words| text.contains(words)) {
        return Some(FailureKind::Conflicts(conflicts(text)));
    }
    let nothing = ["nothing to commit", "nothing added to commit", "no changes added to commit"];
    text.lines().any(|line| nothing.iter().any(|words| line.starts_with(words))).then_some(FailureKind::NothingToCommit)
}

/// The files git names. What it says about them is for people and may leave some out; the status of the repository has them all.
fn conflicts(text: &str) -> Vec<RepoPath> {
    let mut files: Vec<RepoPath> = text
        .lines()
        .filter_map(|line| {
            if let Some(rest) = line.strip_prefix("CONFLICT (") {
                let rest = rest.split_once("): ")?.1;
                rest.strip_prefix("Merge conflict in ").or_else(|| rest.split_once(" deleted in ").map(|(file, _)| file))
            } else {
                line.strip_suffix(": needs merge").or_else(|| line.strip_prefix("U\t"))
            }
        })
        .filter_map(path)
        .collect();
    files.sort();
    files.dedup();
    files
}

/// A hook of this repository said no in words of git. Most hooks only end with an error; whoever runs a command that has hooks tells those.
fn hook(text: &str) -> Option<FailureKind> {
    if text.contains("The pre-rebase hook refused to rebase") {
        return Some(FailureKind::Hook("pre-rebase".into()));
    }
    if text.contains("aborted by hook") || text.contains("aborted by the reference-transaction hook") {
        return Some(FailureKind::Hook("reference-transaction".into()));
    }
    if text.contains("'prepare-commit-msg' hook failed") {
        return Some(FailureKind::Hook("prepare-commit-msg".into()));
    }
    // `error: cannot run .git/hooks/pre-commit: Permission denied`
    let line = last_line_with(text, "cannot run ")?;
    let program = after(line, "cannot run ")?.split_once(": ")?.0;
    let (folder, name) = program.rsplit_once(['/', '\\'])?;
    folder.ends_with("hooks").then(|| FailureKind::Hook(name.to_owned()))
}

/// A branch, a tag, a folder of some name stands in the way.
fn names(text: &str) -> Option<FailureKind> {
    if let Some(name) = between(text, "he branch '", "' is not fully merged") {
        return BranchName::new(name).ok().map(FailureKind::NotMerged);
    }
    for words in ["is already checked out at ", "is already used by worktree at ", " checked out at ", " used by worktree at "] {
        if let Some(folder) = last_line_with(text, words).and_then(|line| after(line, words)).and_then(quoted) {
            return Some(FailureKind::BranchElsewhere(folder.into()));
        }
    }
    if text.contains("cannot lock ref '") && text.contains(" but expected ") {
        return Some(FailureKind::ChangedMeanwhile);
    }
    let line = text.lines().find(|line| line.starts_with("fatal: ") || line.starts_with("error: "))?;
    let line = line.split_once(": ")?.1;
    let name = line.split_once(" already exists")?.0;
    let name = quoted(name).or_else(|| name.strip_prefix("remote "))?;
    Some(FailureKind::Exists(name.to_owned()))
}

/// The system refused a file.
fn access(text: &str) -> Option<FailureKind> {
    if let Some(folder) = after(text, "insufficient permission for adding an object to repository database ") {
        return Some(FailureKind::AccessDenied(folder.lines().next().unwrap_or_default().into()));
    }
    let (line, _) = text.lines().find_map(|line| {
        [": Permission denied", ": Read-only file system", ": Operation not permitted"]
            .iter()
            .find_map(|end| line.trim_end().split_once(end))
    })?;
    let place = quoted(line)
        .or_else(|| {
            ["unable to create file ", "unable to create directory ", "cannot open ", "failed to open "]
                .iter()
                .find_map(|words| after(line, words))
        })
        .unwrap_or_default();
    Some(FailureKind::AccessDenied(PathBuf::from(place)))
}

fn path(text: &str) -> Option<RepoPath> {
    RepoPath::new(text).ok()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn at(folder: &Path, text: &str) -> FailureKind {
        explain(&Said { stdout: b"", stderr: text.as_bytes(), folder, git_dirs: &[folder.join(".git")] }).kind
    }

    fn said(text: &str) -> FailureKind {
        at(Path::new("/boats"), text)
    }

    fn files(names: &[&str]) -> Vec<RepoPath> {
        names.iter().map(|name| RepoPath::new(*name).unwrap()).collect()
    }

    #[test]
    fn what_stands_in_the_way_here() {
        use FailureKind as K;
        for (text, wanted) in [
            ("fatal: not a git repository (or any of the parent directories): .git", K::RepositoryGone("/boats".into())),
            ("error: unable to write file x\nfatal: write error: No space left on device", K::DiskFull),
            ("Author identity unknown\n\n*** Please tell me who you are.\n\nRun", K::NoIdentity),
            ("fatal: empty ident name (for <>) not allowed", K::NoIdentity),
            ("error: gpg failed to sign the data:\n[GNUPG:] KEY\nfatal: failed to write commit object", K::Signing),
            (
                "error: Your local changes to the following files would be overwritten by merge:\n\ta b\n\tdir/c\nPlease commit your changes or stash them before you merge.\nAborting",
                K::WouldOverwrite(files(&["a b", "dir/c"])),
            ),
            (
                "error: The following untracked working tree files would be overwritten by checkout:\n\tnew\nPlease move or remove them",
                K::WouldOverwrite(files(&["new"])),
            ),
            ("error: Entry 'a' not uptodate. Cannot merge.", K::WouldOverwrite(files(&["a"]))),
            ("error: cannot rebase: You have unstaged changes.\nerror: Please commit or stash them.", K::WouldOverwrite(vec![])),
            ("U\ta\nerror: Committing is not possible because you have unmerged files.", K::Conflicts(files(&["a"]))),
            ("a: needs merge\nerror: you need to resolve your current index first", K::Conflicts(files(&["a"]))),
            ("error: the branch 'side' is not fully merged", K::NotMerged(BranchName::new("side").unwrap())),
            ("error: The branch 'side' is not fully merged.\nIf you are sure", K::NotMerged(BranchName::new("side").unwrap())),
            ("fatal: 'side' is already checked out at '/w/side'", K::BranchElsewhere("/w/side".into())),
            ("fatal: 'side' is already used by worktree at '/w/side'", K::BranchElsewhere("/w/side".into())),
            ("error: Cannot delete branch 'side' checked out at '/w/side'", K::BranchElsewhere("/w/side".into())),
            ("fatal: a branch named 'side' already exists", K::Exists("side".into())),
            ("fatal: tag 'v1' already exists", K::Exists("v1".into())),
            ("error: remote origin already exists.", K::Exists("origin".into())),
            ("fatal: destination path 'a' already exists and is not an empty directory.", K::Exists("a".into())),
            ("fatal: cannot lock ref 'refs/heads/a': is at 12 but expected 34", K::ChangedMeanwhile),
            ("git-lfs filter-process: 1: git-lfs: not found\nfatal: the remote end hung up unexpectedly", K::LfsMissing),
            ("git: 'lfs' is not a git command. See 'git --help'.", K::LfsMissing),
            ("fatal: The pre-rebase hook refused to rebase.", K::Hook("pre-rebase".into())),
            ("fatal: ref updates aborted by hook", K::Hook("reference-transaction".into())),
            ("fatal: cannot run .git/hooks/pre-commit: Permission denied", K::Hook("pre-commit".into())),
            ("error: unable to create file a b: Permission denied", K::AccessDenied("a b".into())),
            ("fatal: could not open '/b/.git/x' for writing: Permission denied", K::AccessDenied("/b/.git/x".into())),
            (
                "error: insufficient permission for adding an object to repository database .git/objects\nfatal: x",
                K::AccessDenied(".git/objects".into()),
            ),
            ("fatal: refusing to merge unrelated histories", K::Unknown),
            ("", K::Unknown),
        ] {
            assert_eq!(said(text), wanted, "{text}");
        }
    }

    /// A repository with a folder for its refs.
    fn repository() -> (tempfile::TempDir, PathBuf) {
        let folder = tempfile::tempdir().unwrap();
        let root = bytes::real(folder.path()).join("boats");
        std::fs::create_dir_all(root.join(".git/refs/heads")).unwrap();
        (folder, root)
    }

    #[test]
    fn only_locks_of_this_repository_are_told() {
        let (_folder, root) = repository();
        for (named, wanted) in [
            (format!("fatal: Unable to create '{}/.git/index.lock': File exists.", root.display()), ".git/index.lock"),
            ("fatal: Unable to create '.git/refs/heads/a.lock': File exists.".to_owned(), ".git/refs/heads/a.lock"),
            ("error: could not lock config file .git/config: File exists".to_owned(), ".git/config.lock"),
            ("Unable to create '/etc/x.lock': File exists\nUnable to create '.git/index.lock': File exists".to_owned(), ".git/index.lock"),
        ] {
            assert_eq!(at(&root, &named), FailureKind::Locked(root.join(wanted)), "{named}");
        }
        for named in
            ["/etc/passwd", "/etc/x.lock", ".git/config", "a.lock", ".git/../a.lock", ".git/none/a.lock", ".git/refs/../../../a.lock"]
        {
            assert_eq!(at(&root, &format!("fatal: Unable to create '{named}': File exists.")), FailureKind::Unknown, "{named}");
        }
    }

    #[test]
    fn only_the_folder_that_was_opened_is_offered_to_be_trusted() {
        let (_folder, root) = repository();
        let text = |folder: &Path| format!("fatal: detected dubious ownership in repository at '{}'\nTo add", folder.display());
        let looked_for = |text: &str| {
            let folder = root.join(".git/refs");
            explain(&Said { stdout: b"", stderr: text.as_bytes(), folder: &folder, git_dirs: &[] }).kind
        };
        assert_eq!(at(&root, &text(&root)), FailureKind::OwnedByOther(root.clone()));
        assert_eq!(looked_for(&text(&root)), FailureKind::OwnedByOther(root.clone()));
        for other in [Path::new("*"), Path::new("/etc"), Path::new("/"), &root.join("sub")] {
            assert_eq!(at(&root, &text(other)), FailureKind::Unknown, "{}", other.display());
        }
        assert_eq!(looked_for(&text(Path::new("*"))), FailureKind::Unknown);
    }

    #[test]
    fn the_other_side_can_say_nothing_about_this_computer() {
        let (_folder, root) = repository();
        for text in [
            format!("fatal: Unable to create '{}/.git/index.lock': File exists.", root.display()),
            format!("fatal: detected dubious ownership in repository at '{}'", root.display()),
            "error: Your local changes to the following files would be overwritten by merge:".to_owned(),
            "fatal: write error: No space left on device".to_owned(),
            "fatal: 'side' is already checked out at '/w/side'".to_owned(),
            "fatal: could not open '/b/x' for writing: Permission denied".to_owned(),
            "fatal: cannot run .git/hooks/pre-commit: x".to_owned(),
            "fatal: not a git repository".to_owned(),
        ] {
            assert_ne!(at(&root, &text), FailureKind::Unknown, "{text}");
            assert_eq!(at(&root, &format!("remote: {text}\nfatal: the other side ended")), FailureKind::Unknown, "{text}");
        }
    }

    #[test]
    fn what_a_partial_clone_left_out_is_told() {
        let explained = |text: &str| explain(&Said { stdout: b"", stderr: text.as_bytes(), folder: Path::new("/"), git_dirs: &[] });
        for text in [
            "warning: lazy fetching disabled; some objects may not be available\nfatal: could not fetch 12 from promisor remote",
            "fatal: transport 'https' not allowed\nfatal: could not fetch 12 from promisor remote",
        ] {
            assert_eq!(explained(text).kind, FailureKind::ContentMissing, "{text}");
        }
        assert_eq!(explained("fatal: bad object 12").kind, FailureKind::Unknown);
        assert_eq!(explained("remote: lazy fetching disabled").kind, FailureKind::Unknown);
    }

    #[test]
    fn what_stands_in_the_answer_counts_too() {
        let read = |text: &str| explain(&Said { stdout: text.as_bytes(), stderr: b"", folder: Path::new("/"), git_dirs: &[] }).kind;
        assert_eq!(read("On branch main\nnothing to commit, working tree clean\n"), FailureKind::NothingToCommit);
        assert_eq!(
            read(
                "Auto-merging a\nCONFLICT (content): Merge conflict in a\nCONFLICT (modify/delete): un deleted in 12 and modified in HEAD.\nAutomatic merge failed; fix conflicts and then commit the result.\n"
            ),
            FailureKind::Conflicts(files(&["a", "un"]))
        );
    }

    #[test]
    fn the_whole_text_is_kept_without_secrets() {
        let failure = explain(&Said {
            stdout: b"",
            stderr: b"fatal: odd https://mara:secret@git.example/a\n",
            folder: Path::new("/"),
            git_dirs: &[],
        });
        assert_eq!(failure.details, "fatal: odd https://git.example/a");
    }

    proptest! {
        #[test]
        fn nothing_breaks_it(bytes in proptest::collection::vec(any::<u8>(), 0..200), text in "((fatal|error|remote|CONFLICT \\(|Unable to create|already exists|cannot run|: |'|/|\\t|\\n| )[a-zé]{0,3}){0,20}") {
            let _ = explain(&Said { stdout: &bytes, stderr: text.as_bytes(), folder: Path::new("/"), git_dirs: &[] });
            let _ = explain(&Said { stdout: text.as_bytes(), stderr: &bytes, folder: Path::new("/"), git_dirs: &[] });
        }
    }
}
