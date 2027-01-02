//! Changing a repository.
//!
//! # The course of every operation
//! 1. *Look*: what it could overwrite, from the repository itself and not from what a window shows.
//! 2. *Keep*: what would be lost is put where it can be taken back: files to the trash, commits and what is staged by a ref ([`Undo`]).
//! 3. *Do*: git does it, with progress.
//! 4. *Read again*: what is told in the end is what the repository says.
//!
//! What the user has to decide is given back, as a [`FailureKind`] or as the outcome of the operation, and never decided here.
//!
//! # While one runs
//! In one repository, all its worktrees together, only one operation runs at a time; the next one waits. A program in a terminal does not wait: what it
//! changed between the look and the end is noticed, and the operation says `ChangedMeanwhile`.
//!
//! The future of an operation has to be awaited to its end. It is stopped with [`Control::cancel`], and then it tidies up before it ends. If the app is
//! killed in the middle, everything is still there: in the repository, in the trash, or behind an [`Undo`].

mod branch;
mod clone;
mod commit;
mod conflict;
mod discard;
mod index;
mod join;
mod keep;
mod kept;
mod landing;
mod large;
mod missing;
mod remote;
mod reset;
mod rewrite;
mod stash;
mod tag;
mod trace;
mod upkeep;
mod waiting;
mod worktree;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex as Lock, PoisonError, Weak},
    time::Duration,
};

use asya_for_git_model::{
    BranchName, ChangeKind, Failure, FailureKind, Head, ObjectId, Operation, OperationKind, Progress, RefName, RepoPath, Revision, Status,
    Tracking,
};
use tempfile::TempDir;
use tokio::sync::{
    Mutex, OwnedMutexGuard,
    mpsc::{Sender, UnboundedSender},
};
use tokio_util::sync::CancellationToken;

use crate::{
    Repository,
    bytes::{self, Malformed},
    failure::of_system,
    run::{Asking, Command, Output, SPACE},
};

pub use branch::{Carry, Delete, PullBranch, Switch, Switched};
pub use clone::{CloneRequest, Created, NewRepository};
pub use commit::{Commit as CommitRequest, Committed, Part, Picked};
pub use conflict::{Side, Solved};
pub use discard::{Discarded, Gone, SeenChanges, ToTrash, Trashed};
pub use join::{Ahead, Joined, MergeKind};
pub use keep::{KeptFrom, Takes, Undo, UndoState};
pub use kept::{KeptFile, KeptKind, KeptWork};
pub use remote::{Fetched, Lease, Pull, Pulled, Push};
pub use reset::ResetKind;
pub use rewrite::Step;
pub use upkeep::{Ignored, LockFile, SettledSubmodules};
pub use worktree::{Checkout, Leaving, Removed};

/// One that is older was left by an app that was killed.
const LEFT_BEHIND: Duration = Duration::from_hours(24);
/// So many bytes of names go into one command. Windows takes 32 KB.
const ARGUMENTS: usize = 16 * 1024;
/// Another program holds a lock for a moment, as every `git status` in a terminal does.
const LOCK_WAITS: [Duration; 5] =
    [Duration::from_millis(50), Duration::from_millis(100), Duration::from_millis(250), Duration::from_millis(600), Duration::from_secs(1)];

/// How an operation is watched and stopped, and what it may ask.
#[derive(Debug, Clone, Default)]
pub struct Control {
    /// Stops it. It still tidies up, so its future has to be awaited.
    pub cancel: CancellationToken,
    /// Hears how far it is.
    pub progress: Option<UnboundedSender<Progress>>,
    /// Hears what a command that may start hooks writes, line by line while it runs: what the hooks say, and git about them. Plain text without secrets; how
    /// far it is stands in [`Self::progress`] alone. Nobody waits for room in the channel: what finds none is left out, and a line says how many that were.
    pub lines: Option<Sender<String>>,
    /// Lets git ask for a sign-in or a passphrase where it reaches a remote.
    pub asking: Option<Asking>,
    /// The user chose a folder of this computer as the remote. Without it none is opened, since the configuration of a stranger's repository can name one.
    pub folders: bool,
    /// Fetches also for submodules that are checked out, if the branch at the remote names a commit that is not here. Only where the user waits for it.
    pub submodules: bool,
    /// Lets git tidy up in the repository after a fetch, if it finds that it is time (`git maintenance run --auto`). It does that on its own, beside whatever
    /// comes next. Without it nothing of a fetch goes on once it has ended, and git tidies up after another command.
    pub tidies: bool,
}

impl Control {
    fn over(&self, command: Command) -> Command {
        let command = command.writes().cancelled_by(self.cancel.clone());
        match &self.progress {
            Some(progress) => command.tells(progress.clone()),
            None => command,
        }
    }

    /// For a command that reaches a remote, and for no other: what runs here alone, with hooks of the repository, never gets the way to a sign-in.
    fn asks(&self, command: Command) -> Command {
        match &self.asking {
            Some(asking) => command.may_ask(asking.clone()),
            None => command,
        }
    }
}

/// For commits that are made again one by one and for a stash that comes back. If a folder has another name here, git would carry a new file of theirs into it, and
/// onto an ignored one that stands there. No look beforehand can tell where. So each file comes back under the name it has in its commit. A merge keeps what
/// git does: there the whole result is known before it begins.
pub(crate) const NO_FOLDER_RENAMES: &str = "merge.directoryRenames=false";

/// Whose turn it is, for each repository that is open: by the folder all its worktrees share.
static TURNS: LazyLock<Lock<HashMap<PathBuf, Weak<Mutex<()>>>>> = LazyLock::new(Lock::default);

/// The common course: whoever holds it is the only one who changes this repository.
pub(crate) struct Course<'a> {
    pub(crate) repository: &'a Repository,
    pub(crate) control: &'a Control,
    _turn: Option<OwnedMutexGuard<()>>,
}

impl<'a> Course<'a> {
    /// Waits for its turn.
    pub(crate) async fn begin(repository: &'a Repository, control: &'a Control) -> Result<Self, Failure> {
        let turn = {
            let mut turns = TURNS.lock().unwrap_or_else(PoisonError::into_inner);
            turns.retain(|_, turn| turn.strong_count() > 0);
            let place = bytes::real(&repository.layout().common_dir);
            let known = turns.get(&place).and_then(Weak::upgrade);
            known.unwrap_or_else(|| {
                let turn = Arc::new(Mutex::new(()));
                turns.insert(place, Arc::downgrade(&turn));
                turn
            })
        };
        let turn = tokio::select! {
            biased;
            () = control.cancel.cancelled() => return Err(Failure::new(FailureKind::Cancelled)),
            turn = turn.lock_owned() => turn,
        };
        sweep(&repository.layout().git_dir);
        Ok(Self { repository, control, _turn: Some(turn) })
    }

    /// The same course in another worktree of the repository. It is its turn already.
    pub(crate) fn over<'b>(&'b self, repository: &'b Repository) -> Course<'b> {
        Course { repository, control: self.control, _turn: None }
    }

    /// A command that may be stopped and that tells how far it is.
    pub(crate) fn command(&self, name: &'static str) -> Command {
        self.control.over(self.repository.command(name))
    }

    /// A short command that puts something in order. It is not stopped, since a half order is none.
    pub(crate) fn tidy(&self, name: &'static str) -> Command {
        self.repository.command(name).writes_inside()
    }

    /// Between two steps.
    pub(crate) fn go_on(&self) -> Result<(), Failure> {
        if self.control.cancel.is_cancelled() { Err(Failure::new(FailureKind::Cancelled)) } else { Ok(()) }
    }

    /// Runs a command that may start hooks. A failure of a hook is told as one, with its name.
    pub(crate) async fn hooked(&self, command: Command) -> Result<Output, Failure> {
        let space = self.space()?;
        let events = space.path().join("events");
        let command = match &self.control.lines {
            Some(lines) => command.says(lines.clone()),
            None => command,
        };
        let output = command.variable("GIT_TRACE2_EVENT", &events).run().await?;
        if output.code == Some(0) {
            return Ok(output);
        }
        let failure = self.repository.explained(&output.stdout, &output.stderr);
        let hook = std::fs::read(&events).ok().and_then(|events| trace::failed_hook(&events));
        Err(match hook {
            Some(hook) if failure.kind == FailureKind::Unknown => Failure { kind: FailureKind::Hook(hook), ..failure },
            _ => failure,
        })
    }

    /// Runs a command that needs a lock for a moment, again if another program has it.
    pub(crate) async fn unlocked(&self, command: impl Fn() -> Command) -> Result<Output, Failure> {
        for wait in LOCK_WAITS {
            match command().done().await {
                Err(Failure { kind: FailureKind::Locked(_), .. }) => tokio::time::sleep(wait).await,
                answer => return answer,
            }
        }
        command().done().await
    }

    /// A folder for a moment, next to git's own files, where the disk is the same.
    pub(crate) fn space(&self) -> Result<TempDir, Failure> {
        let git_dir = &self.repository.layout().git_dir;
        tempfile::Builder::new().prefix(SPACE).tempdir_in(git_dir).map_err(|error| of_system(git_dir, &error))
    }

    /// The state of the working tree now, all of it.
    pub(crate) async fn status(&self) -> Result<Status, Failure> {
        Ok(self.repository.status(usize::MAX).await?.status)
    }

    /// The object a ref stands at, or `HEAD`. None if there is none.
    pub(crate) async fn at(&self, name: Option<&RefName>) -> Result<Option<ObjectId>, Failure> {
        let revision = name.map_or(Revision::Head, |name| Revision::Ref(name.clone()));
        let answer = self.repository.command("rev-parse").options(&["--verify", "--quiet"]).value(&revision).done_with(&[0, 1]).await?;
        Ok(if answer.code == Some(0) { bytes::id(bytes::one_answer(&answer.stdout)) } else { None })
    }

    /// The commit a revision means.
    pub(crate) async fn commit_of(&self, revision: &Revision) -> Result<ObjectId, Failure> {
        let answer = self.repository.command("rev-list").options(&["--no-walk", "--max-count=1"]).end_of_options().value(revision);
        let answer = answer.no_paths().done().await?;
        bytes::id(bytes::one_answer(&answer.stdout)).ok_or_else(|| Failure::new(FailureKind::NotFound))
    }

    /// What `HEAD` stands at, as the user saw it, or `ChangedMeanwhile`.
    pub(crate) async fn head_as_seen(&self, seen: Option<&ObjectId>) -> Result<Status, Failure> {
        let status = self.status().await?;
        if status.head.commit() == seen { Ok(status) } else { Err(Failure::new(FailureKind::ChangedMeanwhile)) }
    }

    /// The same with the branch, for what would else land on another one: two branches can stand at one commit. `on` is none if no branch was checked out.
    pub(crate) async fn branch_as_seen(&self, on: Option<&BranchName>, seen: Option<&ObjectId>) -> Result<Status, Failure> {
        let status = self.head_as_seen(seen).await?;
        if status.head.branch() == on { Ok(status) } else { Err(Failure::new(FailureKind::ChangedMeanwhile)) }
    }

    /// Once more right before something is written, without reading all files again. Another program does not wait for its turn.
    pub(crate) async fn is_still_on(&self, on: Option<&BranchName>, seen: Option<&ObjectId>) -> Result<(), Failure> {
        let is_same = self.checked_out().await?.as_ref() == on && self.at(None).await?.as_ref() == seen;
        if is_same { Ok(()) } else { Err(Failure::new(FailureKind::ChangedMeanwhile)) }
    }

    /// The branch `HEAD` names.
    pub(crate) async fn checked_out(&self) -> Result<Option<BranchName>, Failure> {
        // 1: it stands at a commit itself.
        let named = self.repository.command("symbolic-ref").options(&["--quiet", "HEAD"]).done_with(&[0, 1]).await?;
        Ok(RefName::new(bytes::one_answer(&named.stdout)).ok().and_then(|name| name.branch()))
    }

    /// Files that would be written over or taken away although Git does not know them, if the working tree goes from one commit to another. Git itself
    /// spares only those that no `.gitignore` names, and `.env` is often named there and nowhere else kept.
    pub(crate) async fn in_the_way(&self, from: Option<&ObjectId>, to: &ObjectId) -> Result<Vec<RepoPath>, Failure> {
        let empty = self.repository.layout().objects.empty_tree();
        let revisions = [from.map_or(empty, |id| Revision::Object(id.clone())), Revision::Object(to.clone())];
        let command = self.repository.command("diff").options(&["--name-only", "--diff-filter=A", "--no-renames", "-z", "--no-ext-diff"]);
        let command = revisions.iter().fold(command.option("--ignore-submodules=none").end_of_options(), Command::value);
        let mut files = self.unknown(crate::read::parse_paths(&command.no_paths().done().await?.stdout)?).await?;
        for path in std::mem::take(&mut files) {
            if !self.is_left_submodule(&path).await? {
                files.push(path);
                continue;
            }
            // Git leaves the folder of a submodule when a commit without it is checked out, and takes it again as it is.
            let command =
                self.repository.command("ls-tree").options(&["-z", "--full-tree"]).end_of_options().value(&Revision::Object(to.clone()));
            if !command.path(&path).done().await?.stdout.starts_with(b"160000 ") {
                files.push(path);
            }
        }
        files.sort();
        Ok(files)
    }

    /// Whether a submodule of this repository was checked out there: a file leads to where git keeps it, and its configuration leads back. Only then both were looked
    /// through, with the repositories in that folder.
    async fn is_left_submodule(&self, path: &RepoPath) -> Result<bool, Failure> {
        let layout = self.repository.layout();
        let Some(folder) = layout.root.as_deref().and_then(|root| bytes::in_folder(root, path)) else { return Ok(false) };
        let file = folder.join(".git");
        // No link: where that leads can be another place a moment later.
        let named = if file.symlink_metadata().is_ok_and(|found| found.is_file()) {
            crate::trust::named_in_file(&file).ok().flatten()
        } else {
            None
        };
        let kept = named
            .map(|target| bytes::real(&target))
            .filter(|target| [&layout.git_dir, &layout.common_dir].iter().any(|own| target.starts_with(bytes::real(own).join("modules"))));
        let Some(kept) = kept else { return Ok(false) };
        let command = self.repository.command_in(folder.clone(), "config").options(&["-z", "--get", "core.worktree"]);
        let answer = command.done_with(&[0, 1]).await?;
        let back = bytes::path(answer.stdout.strip_suffix(b"\0").unwrap_or(&answer.stdout));
        Ok(answer.code == Some(0) && back.is_some_and(|back| crate::trust::where_it_leads(&kept, &back) == bytes::real(&folder)))
    }

    /// The same for commits that are made again, or taken back with `back`, one by one. Every file they touch can come to the disk: one that a commit adds and a
    /// later one deletes, and one that is changed there and gone here, which git writes for the user to decide. Only what every one of them takes away never does.
    pub(crate) async fn in_the_way_of_steps(&self, commits: &[ObjectId], back: bool) -> Result<Vec<RepoPath>, Failure> {
        if commits.is_empty() {
            return Ok(Vec::new());
        }
        let command = self.repository.command("log").options(&["--stdin", "--no-walk=unsorted", "--format=", "--name-status", "-z"]);
        let command = command.options(&["--no-renames", "--diff-merges=first-parent", "--root", "--no-ext-diff", "--no-show-signature"]);
        let input = commits.iter().flat_map(|id| format!("{id}\n").into_bytes()).collect();
        let answer = command.input(input).done().await?;
        let takes_away: &[u8] = if back { b"A" } else { b"D" };
        let steps = bytes::records(&answer.stdout, 2)?.into_iter().filter(|step| step[0] != takes_away);
        let files = steps.map(|step| RepoPath::new(step[1]).map_err(|_| Malformed("the path of a file"))).collect::<Result<Vec<_>, _>>()?;
        self.unknown(files).await
    }

    /// Files that nothing would keep if git put the changes of tracked files aside or gave them up: those that Git does not know and that stand where a
    /// tracked one is gone, as in a folder that took its place. `git stash` and `git reset` take them away without a word. What stands under the name of a
    /// changed file itself, its old one too, goes along with the changes, and with `new_files` so does what the status calls new.
    pub(crate) async fn beside_changes(&self, status: &Status, new_files: bool) -> Result<Vec<RepoPath>, Failure> {
        let files = self.unknown(busy(status)).await?;
        Ok(self.without_those_along(files, status, new_files))
    }

    /// Leaves those out that go along when all changes are put aside.
    pub(crate) fn without_those_along(&self, mut files: Vec<RepoPath>, status: &Status, new_files: bool) -> Vec<RepoPath> {
        let root = self.repository.layout().root.as_deref();
        // A repository in a folder is told as one name, and git takes nothing of it along.
        let is_folder = |file: &RepoPath| {
            root.and_then(|root| bytes::in_folder(root, file))
                .is_none_or(|place| place.symlink_metadata().is_ok_and(|found| found.is_dir()))
        };
        let goes_along = |file: &RepoPath| {
            status.changes.iter().any(|change| {
                let is_old_name = change.kind == ChangeKind::Renamed && change.from.as_ref() == Some(file);
                is_old_name || (change.path == *file && (new_files || change.tracking == Tracking::Tracked))
            })
        };
        files.retain(|file| is_folder(file) || !goes_along(file));
        files
    }

    /// Whether all changes can be put aside, by us or by git itself. `git add --intent-to-add` notes a name without a content: git can't make a stash with one,
    /// and a hard reset would take the file away.
    pub(crate) async fn can_be_put_aside(&self, status: &Status, new_files: bool) -> Result<(), Failure> {
        let mut files = only_noted(status);
        files.extend(self.beside_changes(status, new_files).await?);
        files.sort();
        files.dedup();
        if files.is_empty() { Ok(()) } else { Err(Failure::new(FailureKind::WouldOverwrite(files))) }
    }

    /// Whether the user lets git put changes aside for this kind of operation (`merge.autoStash`, `rebase.autoStash`).
    pub(crate) async fn puts_aside_itself(&self, setting: &'static str) -> Result<bool, Failure> {
        let command = self.repository.command("config").options(&["--type=bool", "--get", setting]);
        Ok(bytes::one_answer(&command.done_with(&[0, 1]).await?.stdout) == b"true")
    }

    /// Those of these files that stand on the disk and that Git does not know.
    pub(crate) async fn unknown(&self, mut files: Vec<RepoPath>) -> Result<Vec<RepoPath>, Failure> {
        let Some(root) = self.repository.layout().root.clone() else { return Ok(Vec::new()) };
        files.sort();
        files.dedup();
        let within = root.clone();
        let found = tokio::task::spawn_blocking(move || files.iter().filter_map(|path| met(&within, path)).collect::<Vec<_>>());
        let found = found.await.map_err(|error| Failure::with_details(FailureKind::Unknown, error.to_string()))?;
        let mut unknown = Vec::new();
        for names in portions(&found) {
            // Without an `--exclude` it lists the ignored ones too.
            let command = self.repository.command("ls-files").options(&["--others", "-z"]);
            let answer = names.iter().fold(command, Command::path).done().await?;
            unknown.extend(crate::read::parse_paths(&answer.stdout)?);
        }
        // A repository that lies where a submodule is to come. Git doesn't name it while it knows other files in that folder, and would go into it.
        let strange: Vec<_> = found
            .into_iter()
            .filter(|path| bytes::in_folder(&root, path).is_some_and(|at| at.join(".git").symlink_metadata().is_ok()))
            .collect();
        if !strange.is_empty() {
            let known = self.repository.checked_out_submodules().await?;
            unknown.extend(strange.into_iter().filter(|path| !known.iter().any(|(own, _)| own == path)));
        }
        unknown.sort();
        unknown.dedup();
        Ok(unknown)
    }

    /// A rebase needs the files as they were committed, unless the user lets git put changes aside for it (`rebase.autoStash`).
    pub(crate) async fn clean_enough(&self, status: &Status) -> Result<(), Failure> {
        let changed =
            status.changes.iter().filter(|change| change.tracking == Tracking::Tracked && (change.submodule.is_none() || change.staged));
        let files: Vec<_> = changed.map(|change| change.path.clone()).collect();
        if files.is_empty() {
            return Ok(());
        }
        if self.puts_aside_itself("rebase.autoStash").await? {
            self.can_be_put_aside(status, false).await
        } else {
            Err(Failure::new(FailureKind::WouldOverwrite(files)))
        }
    }

    /// The same as a failure.
    pub(crate) async fn nothing_in_the_way(&self, from: Option<&ObjectId>, to: &ObjectId) -> Result<(), Failure> {
        let files = self.in_the_way(from, to).await?;
        if files.is_empty() { Ok(()) } else { Err(Failure::new(FailureKind::WouldOverwrite(files))) }
    }
}

/// Files with changes that Git knows.
pub(crate) fn dirty(status: &Status) -> Vec<RepoPath> {
    status.changes.iter().filter(|change| change.tracking == Tracking::Tracked).map(|change| change.path.clone()).collect()
}

/// The same with the old names of renamed files, in order: what a change of the working tree that was cut off leaves alone.
pub(crate) fn busy(status: &Status) -> Vec<RepoPath> {
    let mut files = dirty(status);
    files.extend(status.changes.iter().filter_map(|change| change.from.clone()));
    files.sort();
    files
}

/// Files of which only the name was noted (`git add --intent-to-add`): nothing of them is staged, and yet Git knows them.
fn only_noted(status: &Status) -> Vec<RepoPath> {
    let new = |change: &&asya_for_git_model::Change| {
        change.tracking == Tracking::Tracked
            && !change.staged
            && matches!(change.kind, ChangeKind::Added | ChangeKind::Renamed | ChangeKind::Copied)
    };
    status.changes.iter().filter(new).map(|change| change.path.clone()).collect()
}

/// A merge and the like waits for the user, or files are still in conflict: nothing else begins before that is solved or given up. A bisect goes on beside.
pub(crate) fn nothing_waits(status: &Status) -> Result<(), Failure> {
    let conflicts: Vec<_> = status.conflicts().map(|change| change.path.clone()).collect();
    let waits = status.operation.as_ref().is_some_and(|operation| !beside(operation));
    if waits || !conflicts.is_empty() { Err(Failure::new(FailureKind::Conflicts(conflicts))) } else { Ok(()) }
}

/// A squash that waits for its commit is an ordinary set of changes once nothing is in conflict.
fn beside(operation: &Operation) -> bool {
    matches!(operation.kind, OperationKind::Bisect | OperationKind::Squash)
}

/// The branch that is checked out, by its full name. None if there is none.
pub(crate) fn branch_of(head: &Head) -> Option<RefName> {
    head.branch().map(asya_for_git_model::BranchName::to_ref)
}

/// What stands on the disk at this path or on the way to it: the path of the file that is there.
fn met(root: &Path, path: &RepoPath) -> Option<RepoPath> {
    let parts: Vec<_> = path.as_bytes().split(|&byte| byte == b'/').collect();
    (1..=parts.len()).find_map(|count| {
        let name = RepoPath::new(parts[..count].join(&b'/')).ok()?;
        let found = bytes::in_folder(root, &name)?.symlink_metadata().ok()?;
        (count == parts.len() || !found.is_dir()).then_some(name)
    })
}

/// As many names as one command takes.
pub(crate) fn portions(paths: &[RepoPath]) -> impl Iterator<Item = &[RepoPath]> {
    let mut rest = paths;
    std::iter::from_fn(move || {
        let mut size = 0;
        let fits = rest.iter().take_while(|path| {
            size += path.as_bytes().len() + 16;
            size < ARGUMENTS
        });
        let count = fits.count().max(1).min(rest.len());
        let (now, later) = rest.split_at(count);
        rest = later;
        (!now.is_empty()).then_some(now)
    })
}

/// Paths for `-z --stdin`.
pub(crate) fn listed<'a>(paths: impl IntoIterator<Item = &'a RepoPath>) -> Vec<u8> {
    paths.into_iter().flat_map(|path| [path.as_bytes(), b"\0"].concat()).collect()
}

/// Takes away what an app that was killed left behind. Nothing in it is anybody's: only copies of an index and notes.
fn sweep(git_dir: &Path) {
    let Ok(entries) = git_dir.read_dir() else { return };
    for entry in entries.flatten() {
        let old = || entry.metadata().ok()?.modified().ok()?.elapsed().ok().filter(|age| *age > LEFT_BEHIND);
        if entry.file_name().to_string_lossy().starts_with(SPACE) && old().is_some() {
            // If it can't be taken away now, it can the next time.
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_lists_go_in_portions() {
        let paths: Vec<_> = (0..3_000).map(|number| RepoPath::new(format!("a/file/{number}")).unwrap()).collect();
        let parts: Vec<_> = portions(&paths).collect();
        assert!(parts.len() > 1);
        assert_eq!(parts.concat(), paths);
        assert_eq!(portions(&[]).count(), 0);
        let long = [RepoPath::new("x".repeat(ARGUMENTS * 2)).unwrap()];
        assert_eq!(portions(&long).count(), 1);
    }

    #[test]
    fn what_stands_in_the_way() {
        let folder = tempfile::tempdir().unwrap();
        let path = |name: &str| RepoPath::new(name).unwrap();
        std::fs::write(folder.path().join("file"), "x").unwrap();
        std::fs::create_dir(folder.path().join("folder")).unwrap();
        let meet = |name: &str| met(folder.path(), &path(name));
        assert_eq!(meet("file"), Some(path("file")));
        assert_eq!(meet("file/below"), Some(path("file")));
        assert_eq!(meet("folder"), Some(path("folder")));
        assert_eq!(meet("folder/new"), None);
        assert_eq!(meet("none"), None);
    }
}
