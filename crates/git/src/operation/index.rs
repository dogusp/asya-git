//! Indexes: the user's own, and one of ours for a moment.
//!
//! What the user staged in a terminal is work like any other. A commit is put together in an index of ours (`GIT_INDEX_FILE`), a copy of the user's, so
//! that git finds in it which files it has read already. The user's own is only changed after the commit is there, and only for the files that went in.

use std::{
    collections::HashMap,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use asya_for_git_model::{ChangeKind, Failure, FailureKind, ObjectId, RepoPath, Revision};
use tempfile::TempDir;

use super::{Course, LOCK_WAITS, listed, portions};
use crate::{
    Repository,
    bytes::{self, Entering, Malformed},
    failure::of_system,
    run::{Command, Raw},
};

/// What stands in a tree or an index under a name: a mode and an object. None for nothing.
pub(super) type Entry = Option<(u32, ObjectId)>;

/// An index of ours. It goes with its folder.
pub(super) struct OwnIndex {
    space: TempDir,
}

impl OwnIndex {
    fn file(&self) -> PathBuf {
        self.space.path().join("index")
    }

    pub(super) fn with(&self, command: Command) -> Command {
        command.variable("GIT_INDEX_FILE", self.file())
    }
}

/// Git for Windows takes no name into an index that Windows can't have, such as `aux.c`, not even out of a commit that has it (`verify_path` in its
/// `read-cache.c`), and `update-index` passes over it without a failure. Nobody could commit anything there. So such a name is let in, and only such a one: with this setting
/// git would also take `git~1/config`, and hooks see our index ([`bytes::entering`]). To take a name out of an index it is always set.
const ANY_NAME: &str = "core.protectNTFS=false";

/// How strict git has to be with names that go into an index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Strictness {
    /// As it is by itself.
    Own,
    /// There are names among them that Windows can't have.
    AnyName,
}

impl Strictness {
    /// For these names. What goes is no danger, whatever its name.
    ///
    /// # Errors
    /// For one that could be another file on the disk, or one of Git's own. `update-index` would leave it out in silence.
    pub(super) fn of<'n>(entries: impl IntoIterator<Item = (&'n RepoPath, &'n Entry)>) -> Result<Self, Failure> {
        let mut strictness = Self::Own;
        for (file, entry) in entries {
            let is_link = entry.as_ref().is_some_and(|(mode, _)| mode & 0o170_000 == 0o120_000);
            match bytes::entering(file, is_link) {
                Entering::AsItIs => {}
                Entering::Never if entry.is_some() => return Err(led_elsewhere(file)),
                Entering::Unasked | Entering::Never => strictness = Self::AnyName,
            }
        }
        Ok(strictness)
    }

    pub(super) fn with(self, command: Command) -> Command {
        match self {
            Self::Own => command,
            Self::AnyName => command.setting(ANY_NAME),
        }
    }
}

/// Not `NoSuchName`: nobody can leave it out of a commit, as it stands in the last one or in the index already.
fn led_elsewhere(file: &RepoPath) -> Failure {
    let details = format!(
        "The repository has a file with the name {file}. On some systems that is another file, maybe one of Git's own, so Git does not take it."
    );
    Failure::with_details(FailureKind::Unknown, details)
}

fn within(index: Option<&OwnIndex>, command: Command) -> Command {
    match index {
        Some(index) => index.with(command),
        None => command,
    }
}

/// Whether something stands on the disk that can go into an index under this name: a file, a link, or a repository in a folder. Also false behind a link, and
/// where a folder stands now: git would fail at both.
///
/// # Errors
/// If nobody can tell: this system has no file of this name, or does not let us look. Git takes only what is surely missing for deleted too
/// (`is_missing_file_error`).
fn is_there(root: &Path, file: &RepoPath) -> Result<bool, Failure> {
    let Some(place) = bytes::in_folder_or_gone(root, file)? else { return Ok(false) };
    match place.symlink_metadata() {
        Ok(found) => Ok(!found.is_dir() || place.join(".git").symlink_metadata().is_ok()),
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => Ok(false),
        Err(error) => Err(of_system(&place, &error)),
    }
}

/// Whether an empty folder stands there instead of the repository of a submodule, which was not fetched.
fn is_without_repository(root: &Path, file: &RepoPath) -> bool {
    let Some(place) = bytes::in_folder(root, file) else { return false };
    place.symlink_metadata().is_ok_and(|found| found.is_dir()) && place.join(".git").symlink_metadata().is_err()
}

/// What the user's index says of a name.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct Indexed {
    /// Git does not look at the disk for it: a sparse checkout left it out, or the user said so (`--skip-worktree`).
    pub(super) left_out: bool,
    is_submodule: bool,
    /// None also while it is in conflict.
    pub(super) entry: Entry,
}

impl Indexed {
    /// The disk says nothing of it, so what stands here is the answer.
    fn counts_alone(&self, root: &Path, file: &RepoPath) -> bool {
        self.left_out || (self.is_submodule && is_without_repository(root, file))
    }
}

impl Repository {
    /// Of these names those that a commit takes from the user's index, whatever stands on the disk, with what the index has: files that a sparse checkout left out, and submodules
    /// that were not fetched.
    pub(crate) async fn of_index_alone(&self, files: &[RepoPath]) -> Result<HashMap<RepoPath, Entry>, Failure> {
        let Some(root) = &self.layout().root else { return Ok(HashMap::new()) };
        let mut alone = HashMap::new();
        for names in portions(files) {
            let command = names.iter().fold(self.command("ls-files").options(&["-t", "--stage", "-z"]), Command::path);
            let known = parse_indexed(&command.done().await?.stdout)?;
            alone.extend(known.into_iter().filter(|(file, known)| known.counts_alone(root, file)).map(|(file, known)| (file, known.entry)));
        }
        Ok(alone)
    }
}

/// What tells one state of the index from the next: git never writes into it but puts another file in its place.
#[derive(Debug, PartialEq, Eq)]
struct Seen {
    written: std::time::SystemTime,
    size: u64,
    #[cfg(unix)]
    number: u64,
}

impl Seen {
    fn of(index: &Path) -> std::io::Result<Self> {
        let found = index.metadata()?;
        Ok(Self {
            written: found.modified()?,
            size: found.len(),
            #[cfg(unix)]
            number: std::os::unix::fs::MetadataExt::ino(&found),
        })
    }
}

fn same_age(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::File::options().write(true).open(to)?.set_modified(from.metadata()?.modified()?)
}

fn lock_of(index: &Path) -> PathBuf {
    index.with_extension("lock")
}

/// Puts a file in the place of the index while holding git's own lock. Not if somebody else has the lock or has written the index since.
fn take_place(own: &Path, index: &Path, seen: &Seen) -> std::io::Result<bool> {
    let lock = lock_of(index);
    match std::fs::File::options().write(true).create_new(true).open(&lock) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => return Ok(false),
        Err(error) => return Err(error),
    }
    // From here on the lock is ours. It becomes the new index, as with git, or it goes.
    let done = Seen::of(index).and_then(|now| {
        if now != *seen {
            return Ok(false);
        }
        std::fs::rename(own, &lock)?;
        std::fs::rename(&lock, index)?;
        Ok(true)
    });
    if !matches!(done, Ok(true)) {
        let _ = std::fs::remove_file(&lock);
    }
    done
}

impl Course<'_> {
    /// A copy of the user's index.
    pub(super) fn own_index(&self) -> Result<OwnIndex, Failure> {
        let own = OwnIndex { space: self.space()? };
        let (from, to) = (self.repository.layout().git_dir.join("index"), own.file());
        match std::fs::copy(&from, &to) {
            // Git looks into a file that was written at the same moment as the index or later, since its times can't tell then whether it changed. A copy that
            // seems younger would take such a one for known.
            Ok(_) => same_age(&from, &to).map_err(|error| of_system(&from, &error))?,
            // Nothing was ever added.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(of_system(&from, &error)),
        }
        Ok(own)
    }

    /// Makes an index say what a commit says, or nothing at all. What it knows about the files on the disk stays in it.
    ///
    /// # Errors
    /// If the commit has a name that could be another file on the disk. Git checks no such commit out either.
    pub(super) async fn reset_index(&self, index: &OwnIndex, to: Option<&ObjectId>) -> Result<(), Failure> {
        let Some(commit) = to else {
            index.with(self.tidy("read-tree")).option("--empty").done().await?;
            return Ok(());
        };
        let strictness = self.names_in(commit).await??;
        let command = strictness.with(index.with(self.tidy("read-tree")));
        command.options(&["--reset", "-i"]).value(&Revision::Object(commit.clone())).done().await?;
        Ok(())
    }

    /// The same for the user's index. A name that could be another file is left to git then, which takes none into it: nobody else gives this index to a hook, and the
    /// rest has to come back.
    pub(super) async fn read_into_index(&self, tree: &ObjectId) -> Result<(), Failure> {
        let strictness = self.names_in(tree).await?.unwrap_or(Strictness::Own);
        let tree = Revision::Object(tree.clone());
        self.unlocked(|| strictness.with(self.tidy("read-tree")).options(&["--reset", "-i"]).value(&tree)).await?;
        Ok(())
    }

    /// How strict git may be with the names of a commit or tree. This is asked before git reads it: where an index has such a name already, `read-tree` drops it with a word on
    /// stderr and ends with success (Git for Windows 2.56), and the next commit would delete the file.
    async fn names_in(&self, tree: &ObjectId) -> Result<Result<Strictness, Failure>, Failure> {
        let tree = Revision::Object(tree.clone());
        let listed = self.repository.command("ls-tree").options(&["-r", "-z", "--full-tree"]).value(&tree).done().await?;
        Ok(Strictness::of(parse_tree(&listed.stdout)?.iter().map(|(file, entry)| (file, entry))))
    }

    /// The tree of what is staged in the user's index. It fails while files are in conflict.
    pub(super) async fn staged_tree(&self) -> Result<ObjectId, Failure> {
        let own = self.own_index()?;
        self.tree_of(&own).await
    }

    pub(super) async fn tree_of(&self, index: &OwnIndex) -> Result<ObjectId, Failure> {
        let answer = index.with(self.tidy("write-tree")).done().await?;
        Ok(bytes::id(bytes::one_answer(&answer.stdout)).ok_or(Malformed("the tree of an index"))?)
    }

    /// What is staged, with these files as they stand on the disk now: a tree that keeps what a conflict was solved with, or what a reset takes away.
    ///
    /// The disk says nothing of a name that this system can't have. What is staged of it stays then, and if it is in conflict, what the branch has.
    pub(super) async fn tree_with_disk(&self, files: &[RepoPath]) -> Result<ObjectId, Failure> {
        let own = self.own_index()?;
        let (nameless, files): (Vec<_>, Vec<_>) = files.iter().cloned().partition(bytes::has_no_such_name);
        let ours: HashMap<_, _> = self.stages(&nameless).await?.into_iter().map(|(file, [_, ours, _])| (file, ours)).collect();
        if !ours.is_empty() {
            self.put_into(&own, &ours).await?;
        }
        self.take_from_disk(Some(&own), &files).await?;
        self.tree_of(&own).await
    }

    /// Puts these files into an index, our own or without one the user's, as they stand on the disk; one that is gone is taken out. `update-index` takes names
    /// as they are, no patterns, and asks no `.gitignore`.
    ///
    /// Of files that a sparse checkout leaves out and of submodules that were not fetched the disk says nothing: these are the answer, and for them the user's
    /// index counts. It stays as it is, and one of ours gets what stands there.
    ///
    /// # Errors
    /// `AccessDenied` for a file that can't be looked at here. It is never taken for a deleted one, and nothing was changed then.
    pub(super) async fn take_from_disk(&self, index: Option<&OwnIndex>, files: &[RepoPath]) -> Result<Vec<RepoPath>, Failure> {
        let Some(root) = &self.repository.layout().root else { return Ok(Vec::new()) };
        let known = self.indexed(None, files).await?;
        let (mut there, mut gone, mut stays) = (Vec::new(), Vec::new(), HashMap::new());
        for file in files {
            if let Some(known) = known.get(file).filter(|known| known.counts_alone(root, file)) {
                stays.insert(file.clone(), known.entry.clone());
            } else if is_there(root, file)? {
                there.push(file.clone());
            } else {
                gone.push(file.clone());
            }
        }
        self.take_out_of(index, &gone).await?;
        if let Some(own) = index.filter(|_| !stays.is_empty()) {
            self.put_into(own, &stays).await?;
        }
        let stays = stays.into_keys().collect();
        if there.is_empty() {
            return Ok(stays);
        }
        let command = || {
            let command = self.command("update-index").options(&["--add", "--remove", "--replace", "-z", "--stdin"]).input(listed(&there));
            within(index, command)
        };
        self.unlocked(command).await?;
        Ok(stays)
    }

    /// What an index says of these names.
    pub(super) async fn indexed(&self, index: Option<&OwnIndex>, files: &[RepoPath]) -> Result<HashMap<RepoPath, Indexed>, Failure> {
        let mut known = HashMap::new();
        for names in portions(files) {
            let command = within(index, self.repository.command("ls-files")).options(&["-t", "--stage", "-z"]);
            known.extend(parse_indexed(&names.iter().fold(command, Command::path).done().await?.stdout)?);
        }
        Ok(known)
    }

    /// What git would put into the user's index for these files as they stand on the disk, without doing it. Beside it those of which the disk says nothing: those that
    /// [`take_from_disk`](Self::take_from_disk) tells, and names that this system can't have.
    pub(super) async fn on_disk(&self, files: &[RepoPath]) -> Result<(HashMap<RepoPath, Entry>, Vec<RepoPath>), Failure> {
        // A copy and not an empty one: line ends are read with a look at what the index has.
        let own = self.own_index()?;
        let (nameless, here): (Vec<_>, Vec<_>) = files.iter().cloned().partition(bytes::has_no_such_name);
        let mut stays = self.take_from_disk(Some(&own), &here).await?;
        stays.extend(nameless);
        let known = self.indexed(Some(&own), files).await?;
        let entry = |file: &RepoPath| known.get(file).and_then(|known| known.entry.clone());
        Ok((files.iter().map(|file| (file.clone(), entry(file))).collect(), stays))
    }

    /// The tree with these entries and no others. What a partial clone left out may be among them.
    pub(super) async fn tree_from(&self, entries: &HashMap<RepoPath, Entry>) -> Result<ObjectId, Failure> {
        let own = OwnIndex { space: self.space()? };
        self.reset_index(&own, None).await?;
        self.put_into(&own, entries).await?;
        let answer = own.with(self.tidy("write-tree")).option("--missing-ok").done().await?;
        Ok(bytes::id(bytes::one_answer(&answer.stdout)).ok_or(Malformed("the tree of an index"))?)
    }

    /// Puts entries into an index that only becomes a tree.
    ///
    /// # Errors
    /// For a name that could be another file on the disk.
    pub(super) async fn put_into(&self, index: &OwnIndex, entries: &HashMap<RepoPath, Entry>) -> Result<(), Failure> {
        let command = Strictness::of(entries)?.with(index.with(self.tidy("update-index")));
        command.options(&["-z", "--index-info"]).input(self.lines_of(entries)).done().await?;
        Ok(())
    }

    /// The same for one that files are written out of. Git refuses a name that would lead elsewhere.
    pub(super) async fn put_to_write(&self, index: &OwnIndex, entries: &HashMap<RepoPath, Entry>) -> Result<(), Failure> {
        index.with(self.tidy("update-index")).options(&["-z", "--index-info"]).input(self.lines_of(entries)).done().await?;
        Ok(())
    }

    /// Takes names out of an index, whatever stands on the disk.
    pub(super) async fn take_out_of(&self, index: Option<&OwnIndex>, files: &[RepoPath]) -> Result<(), Failure> {
        if !files.is_empty() {
            let options = ["--force-remove", "-z", "--stdin"];
            self.unlocked(|| within(index, self.tidy("update-index")).setting(ANY_NAME).options(&options).input(listed(files))).await?;
        }
        Ok(())
    }

    /// Puts changed files into an index as the status tells them: what is deleted goes, also if something stands on the disk under its name. After
    /// `git rm --cached .env` that is the very file the user wants out of the history, and once it is ignored the status does not name it any more.
    ///
    /// # Errors
    /// `NoSuchName` if something is called deleted only because this system can't have a file of that name. Whoever wants it gone takes it out of the index.
    pub(super) async fn take_changes<'c>(
        &self,
        index: Option<&OwnIndex>,
        changes: impl Iterator<Item = (&'c RepoPath, Option<&'c RepoPath>, ChangeKind)>,
    ) -> Result<(), Failure> {
        let (mut gone, mut there) = (Vec::new(), Vec::new());
        for (path, from, kind) in changes {
            if kind == ChangeKind::Deleted { &mut gone } else { &mut there }.push(path.clone());
            // If something else stands under an old name by now, that is a file of its own, which nobody chose with this one.
            gone.extend(from.filter(|_| kind == ChangeKind::Renamed).cloned());
        }
        let nameless: Vec<_> = gone.iter().filter(|file| bytes::has_no_such_name(file)).cloned().collect();
        let known = self.indexed(None, &nameless).await?;
        if let Some(file) = nameless.iter().find(|file| known.contains_key(*file)) {
            return Err(bytes::no_such_name(file));
        }
        // A name that is new for one file can be the old one of another. Git takes names out first, so such a one is put in again.
        self.take_out_of(index, &gone).await?;
        self.take_from_disk(index, &there).await?;
        Ok(())
    }

    /// What a commit has under these names.
    pub(super) async fn entries(&self, commit: Option<&ObjectId>, files: &[RepoPath]) -> Result<HashMap<RepoPath, Entry>, Failure> {
        let mut entries: HashMap<_, _> = files.iter().map(|file| (file.clone(), None)).collect();
        let Some(commit) = commit else { return Ok(entries) };
        for names in portions(files) {
            let command = self.repository.command("ls-tree").options(&["-z", "--full-tree"]).value(&Revision::Object(commit.clone()));
            let answer = names.iter().fold(command, Command::path).done().await?;
            for (file, entry) in parse_tree(&answer.stdout)? {
                entries.insert(file, entry);
            }
        }
        Ok(entries)
    }

    /// Writes these entries into the user's index and leaves all others alone. Stages of a conflict under these names go.
    pub(super) async fn put_entries(&self, entries: &HashMap<RepoPath, Entry>) -> Result<(), Failure> {
        if entries.is_empty() {
            return Ok(());
        }
        // A new entry does not know that a sparse checkout left the file out, and it would count as deleted.
        let names: Vec<_> = entries.iter().filter(|(_, entry)| entry.is_some()).map(|(file, _)| file.clone()).collect();
        let lines = self.lines_of(entries);
        if self.marked(&names).await?.is_empty() {
            self.unlocked(|| self.tidy("update-index").options(&["-z", "--index-info"]).input(lines.clone())).await?;
        } else {
            self.put_marked(&names, &lines).await?;
        }
        self.refresh().await;
        Ok(())
    }

    /// Those that git was told to leave alone on the disk.
    async fn marked(&self, names: &[RepoPath]) -> Result<Vec<RepoPath>, Failure> {
        let known = self.indexed(None, names).await?;
        Ok(names.iter().filter(|name| known.get(name).is_some_and(|known| known.left_out)).cloned().collect())
    }

    /// Writing entries and marking them are two steps of git. Between them the files would count as deleted, so both are done in a copy, and that takes the place of
    /// the user's index as git would do it. If somebody wrote the index meanwhile, it begins anew.
    async fn put_marked(&self, names: &[RepoPath], lines: &[u8]) -> Result<(), Failure> {
        // Git follows a link here too.
        let place = bytes::real(&self.repository.layout().git_dir.join("index"));
        let refused = |error: std::io::Error| of_system(&place, &error);
        for wait in LOCK_WAITS.into_iter().map(Some).chain([None]) {
            let seen = Seen::of(&place).map_err(refused)?;
            let own = self.own_index()?;
            let marked = self.marked(names).await?;
            own.with(self.tidy("update-index")).options(&["-z", "--index-info"]).input(lines.to_vec()).done().await?;
            own.with(self.tidy("update-index")).options(&["--skip-worktree", "-z", "--stdin"]).input(listed(&marked)).done().await?;
            let rights = place.metadata().map_err(refused)?.permissions();
            std::fs::set_permissions(own.file(), rights).map_err(refused)?;
            match take_place(&own.file(), &place, &seen) {
                Ok(true) => return Ok(()),
                Ok(false) => {}
                Err(error) => return Err(refused(error)),
            }
            if let Some(wait) = wait {
                tokio::time::sleep(wait).await;
            }
        }
        Err(Failure::new(FailureKind::Locked(lock_of(&place))))
    }

    /// Entries as `update-index --index-info` reads them.
    pub(super) fn lines_of(&self, entries: &HashMap<RepoPath, Entry>) -> Vec<u8> {
        let nothing = "0".repeat(self.repository.layout().objects.digits());
        let mut lines = Vec::new();
        // First those that go: a folder can become a file.
        for (file, entry) in entries.iter().filter(|(_, entry)| entry.is_none()).chain(entries.iter().filter(|(_, entry)| entry.is_some()))
        {
            let line = match entry {
                Some((mode, id)) => format!("{mode:06o} {id} 0\t"),
                None => format!("0 {nothing}\t"),
            };
            lines.extend([line.as_bytes(), file.as_bytes(), b"\0"].concat());
        }
        lines
    }

    /// Lets the user's index know again which files it has read, so that the next status is quick. Nothing depends on it.
    pub(super) async fn refresh(&self) {
        let _ = self.tidy("update-index").options(&["-q", "--refresh"]).run().await;
    }

    /// Writes files out of the user's index to the disk. One that is there already is never written over: git says so and leaves it.
    pub(super) async fn write_files(&self, files: &[RepoPath]) -> Result<(), Failure> {
        if files.is_empty() {
            return Ok(());
        }
        self.unlocked(|| self.changing("checkout-index").options(&["-u", "-z", "--stdin"]).input(listed(files))).await?;
        Ok(())
    }

    /// After a change of the working tree was cut off or failed in the middle, git has let go of its lock but may have written some files already. Each that stands on the disk
    /// exactly as the new commit has it or is cut off in it, and only such a one, goes back to what the old commit has. `busy` had changes of the user before.
    pub(super) async fn put_back(&self, from: Option<&ObjectId>, to: &ObjectId, busy: &[RepoPath]) -> Result<(), Failure> {
        let Some(root) = self.repository.layout().root.clone() else { return Ok(()) };
        let old = from.map_or_else(|| self.repository.layout().objects.empty_tree(), |id| Revision::Object(id.clone()));
        let changed = self.repository.changed(&[old, Revision::Object(to.clone())], None).await?;
        let mut names: Vec<RepoPath> = changed.into_iter().flat_map(|file| [Some(file.path), file.from]).flatten().collect();
        names.retain(|name| busy.binary_search(name).is_err());
        names.sort();
        names.dedup();
        // In a sparse checkout these belong into no folder, so that they are missing says nothing.
        let left_out = self.left_out().await?;
        names.retain(|name| left_out.binary_search(name).is_err());
        let differ = self.differ_from(to).await?;
        // Most are as they were when git stops early. They need no look at what is in them.
        let touched = match from {
            Some(from) if !differ.is_empty() => self.differ_from(from).await?,
            _ => differ.clone(),
        };
        let (before, after) = (self.entries(from, &names).await?, self.entries(Some(to), &names).await?);
        let mut back = HashMap::new();
        for name in names {
            let is_file = |entry: &Entry| entry.as_ref().is_some_and(|(mode, _)| *mode != SUBMODULE);
            let (Some(was), Some(is)) = (before.get(&name), after.get(&name)) else { continue };
            let Some(place) = bytes::in_folder(&root, &name) else { continue };
            let there = place.symlink_metadata().is_ok_and(|found| !found.is_dir());
            let is_whole = differ.binary_search(&name).is_err();
            // One that is new in the other commit is in no comparison with the old one. Nothing of the user stood there, or git would not have begun.
            let may_be_begun = was.is_none() || touched.binary_search(&name).is_ok();
            let is_gits = is_whole || (may_be_begun && self.is_begun(to, &name, &place).await);
            if is_file(is) && there && is_gits {
                std::fs::remove_file(&place).map_err(|error| of_system(&place, &error))?;
                back.insert(name, was.clone());
            } else if is_file(was) && place.symlink_metadata().is_err() {
                // Git takes a file away before it writes the new one.
                back.insert(name, was.clone());
            }
        }
        self.put_entries(&back).await?;
        let files: Vec<_> = back.into_iter().filter(|(_, entry)| entry.as_ref().is_some_and(|(mode, _)| *mode != SUBMODULE)).collect();
        self.write_files(&files.into_iter().map(|(name, _)| name).collect::<Vec<_>>()).await
    }

    /// Whether a file is only the beginning of what a commit has there, with its line ends and filters: git could not write more, as the disk was full.
    async fn is_begun(&self, commit: &ObjectId, name: &RepoPath, place: &Path) -> bool {
        let object = [commit.as_str().as_bytes(), b":", name.as_bytes()].concat();
        let whole = self.repository.command("cat-file").option("--filters").value(&Raw(&object)).done().await;
        let begun = if place.symlink_metadata().is_ok_and(|found| found.is_file()) { std::fs::read(place).ok() } else { None };
        whole.ok().zip(begun).is_some_and(|(whole, begun)| whole.stdout.starts_with(&begun))
    }

    /// The files that do not stand on the disk as a commit has them, in order. New ones are not among them.
    pub(super) async fn differ_from(&self, commit: &ObjectId) -> Result<Vec<RepoPath>, Failure> {
        let own = self.own_index()?;
        self.reset_index(&own, Some(commit)).await?;
        // 1: some differ. That is what is asked.
        own.with(self.tidy("update-index")).options(&["-q", "--refresh"]).run().await?;
        let options = ["--name-only", "-z", "--no-ext-diff", "--ignore-submodules=dirty"];
        let mut files = crate::read::parse_paths(&own.with(self.tidy("diff-files")).options(&options).done().await?.stdout)?;
        let left_out = self.left_out().await?;
        files.retain(|name| left_out.binary_search(name).is_err());
        files.sort();
        files.dedup();
        Ok(files)
    }

    /// The files that a sparse checkout leaves out, in order. `S` is their mark (git-ls-files(1), `-t`).
    pub(super) async fn left_out(&self) -> Result<Vec<RepoPath>, Failure> {
        let answer = self.repository.command("ls-files").options(&["-t", "-z"]).done().await?;
        let names: Vec<u8> =
            answer.stdout.split_inclusive(|&byte| byte == 0).filter_map(|line| line.strip_prefix(b"S ")).flatten().copied().collect();
        let mut files = crate::read::parse_paths(&names)?;
        files.sort();
        Ok(files)
    }
}

pub(super) const SUBMODULE: u32 = 0o160_000;

/// `mode SP type SP id TAB path NUL`. A folder is no entry of an index.
fn parse_tree(answer: &[u8]) -> Result<Vec<(RepoPath, Entry)>, Malformed> {
    let mut entries = Vec::new();
    for line in answer.split(|&byte| byte == 0).filter(|line| !line.is_empty()) {
        let (what, path) = bytes::split_once(line, b'\t').ok_or(Malformed("a file of a tree"))?;
        let words: Vec<_> = what.split(|&byte| byte == b' ').filter(|word| !word.is_empty()).collect();
        let [mode, kind, id] = words[..] else { return Err(Malformed("a file of a tree")) };
        if kind == b"tree" {
            continue;
        }
        let path = RepoPath::new(path).map_err(|_| Malformed("the path of a file"))?;
        entries.push((path, bytes::mode(mode).zip(bytes::id(id))));
    }
    Ok(entries)
}

/// `tag SP mode SP id SP stage TAB path NUL`, for a file in conflict once for each stage.
fn parse_indexed(answer: &[u8]) -> Result<HashMap<RepoPath, Indexed>, Malformed> {
    let mut known: HashMap<RepoPath, Indexed> = HashMap::new();
    for line in answer.split(|&byte| byte == 0).filter(|line| !line.is_empty()) {
        let wrong = || Malformed("a file of the index");
        let (what, path) = bytes::split_once(line, b'\t').ok_or_else(wrong)?;
        let words: Vec<_> = what.split(|&byte| byte == b' ').collect();
        let [tag, mode, id, stage] = words[..] else { return Err(wrong()) };
        let found = known.entry(RepoPath::new(path).map_err(|_| wrong())?).or_default();
        found.left_out |= tag == b"S";
        found.is_submodule |= bytes::mode(mode) == Some(SUBMODULE);
        if stage == b"0" {
            found.entry = bytes::mode(mode).zip(bytes::id(id));
        }
    }
    Ok(known)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    /// It may go out of every index, as long as it gets into none.
    #[test]
    fn git_is_loosened_only_for_names_that_are_no_danger() {
        let path = |name: &str| RepoPath::new(name).unwrap();
        let file = || Some((0o100_644, ObjectId::parse(&"1".repeat(40)).unwrap()));
        let of = |name: &str, entry: &Entry| Strictness::of([(&path("bow"), &file()), (&path(name), entry)]);
        assert_eq!(of("a", &file()).unwrap(), Strictness::Own);
        assert_eq!(of("aux.c", &file()).unwrap(), if cfg!(windows) { Strictness::AnyName } else { Strictness::Own });
        assert_eq!(of("git~1/config", &file()).unwrap_err(), led_elsewhere(&path("git~1/config")));
        assert_eq!(of("git~1/config", &None).unwrap(), Strictness::AnyName);
        assert!(Strictness::of(&HashMap::new()).is_ok_and(|strictness| strictness == Strictness::Own));
    }

    #[test]
    fn files_of_a_tree_are_read() {
        let id = "7c41e9a0b1c2d3e4f5061728394a5b6c7d8e9f00";
        let text = format!("100644 blob {id}\ta b\n\0040000 tree {id}\tfolder\0160000 commit {id}\tsub\0");
        let read = parse_tree(text.as_bytes()).unwrap();
        let entry = |name: &str, mode| (RepoPath::new(name).unwrap(), Some((mode, ObjectId::parse(id).unwrap())));
        assert_eq!(read, [entry("a b\n", 0o100_644), entry("sub", SUBMODULE)]);
        assert_eq!(parse_tree(b""), Ok(Vec::new()));
        assert!(parse_tree(b"100644 blob x").is_err());
    }

    #[test]
    fn only_the_index_that_was_seen_is_replaced() {
        let folder = tempfile::tempdir().unwrap();
        let (own, index, lock) = (folder.path().join("own"), folder.path().join("index"), folder.path().join("index.lock"));
        let write = |place: &Path, text: &str| std::fs::write(place, text).unwrap();
        write(&own, "new");
        write(&index, "old");
        let seen = Seen::of(&index).unwrap();
        write(&lock, "somebody");
        assert!(!take_place(&own, &index, &seen).unwrap());
        assert_eq!(std::fs::read(&lock).unwrap(), b"somebody");
        std::fs::remove_file(&lock).unwrap();
        write(&index, "older");
        assert!(!take_place(&own, &index, &seen).unwrap());
        assert_eq!((std::fs::read(&index).unwrap(), lock.exists()), (b"older".to_vec(), false));
        assert!(take_place(&own, &index, &Seen::of(&index).unwrap()).unwrap());
        assert_eq!((std::fs::read(&index).unwrap(), lock.exists(), own.exists()), (b"new".to_vec(), false, false));
    }

    #[test]
    fn a_copy_is_as_old_as_the_index() {
        let folder = tempfile::tempdir().unwrap();
        let (from, to) = (folder.path().join("index"), folder.path().join("copy"));
        std::fs::write(&from, "x").unwrap();
        let then = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        std::fs::File::options().write(true).open(&from).unwrap().set_modified(then).unwrap();
        std::fs::copy(&from, &to).unwrap();
        same_age(&from, &to).unwrap();
        assert_eq!(to.metadata().unwrap().modified().unwrap(), then);
    }

    #[test]
    fn what_an_index_says_is_read() {
        let id = "7c41e9a0b1c2d3e4f5061728394a5b6c7d8e9f00";
        let text = format!("S 100644 {id} 0\ta b\n\0M 160000 {id} 2\tpart\0M 160000 {id} 3\tpart\0H 100755 {id} 0\tc\0");
        let known = parse_indexed(text.as_bytes()).unwrap();
        let of = |name: &str| known[&RepoPath::new(name).unwrap()].clone();
        let entry = |mode| Some((mode, ObjectId::parse(id).unwrap()));
        assert_eq!(of("a b\n"), Indexed { left_out: true, is_submodule: false, entry: entry(0o100_644) });
        assert_eq!(of("part"), Indexed { left_out: false, is_submodule: true, entry: None });
        assert_eq!(of("c"), Indexed { left_out: false, is_submodule: false, entry: entry(0o100_755) });
        assert!(parse_indexed(b"H 100644 x\ta").is_err());
    }

    proptest! {
        #[test]
        fn nothing_breaks_it(bytes in proptest::collection::vec(any::<u8>(), 0..80)) {
            let _ = (parse_tree(&bytes), parse_indexed(&bytes));
        }
    }
}
