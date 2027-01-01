//! Real repositories in a temporary folder. Nothing of the user's own configuration reaches them.

#![allow(dead_code, reason = "each test file uses a part of it")]
#![allow(clippy::unwrap_used, clippy::panic, reason = "a failing step of a test is a failing test")]

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    pin::Pin,
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

use asya_for_git_git::{
    CommitRequest, Committed, Compared, Control, DiffOptions, Found, Git, Install, Part, Picked, ReadDiff, Repository, Trashed, Wanted,
};
use asya_for_git_model::{
    BranchName, Change, CommitText, DiffContent, DiffLine, Failure, FailureKind, Hunk, LineKind, ObjectId, RepoPath, Revision, Status,
};
use tempfile::TempDir;

/// A folder with a configuration of its own, and repositories in it.
pub(crate) struct Harbour {
    folder: PathBuf,
    _goes_with_it: Option<TempDir>,
}

/// A part of a file's name that git would take for a pattern. Windows has no `*` in names.
pub(crate) const PATTERN: &str = if cfg!(windows) { "[abc]" } else { "*" };

/// One repository, driven like in a terminal.
pub(crate) struct Boat {
    pub(crate) root: PathBuf,
    config: PathBuf,
    system: PathBuf,
}

impl Harbour {
    pub(crate) fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        fs::write(
            folder.path().join("config"),
            "[user]\n\tname = Mara\n\temail = mara@boats.example\n[init]\n\tdefaultBranch = main\n[commit]\n\tgpgSign = false\n\
             [core]\n\tautocrlf = false\n\texcludesFile = none\n\tattributesFile = none\n[protocol \"file\"]\n\tallow = always\n[gc]\n\tauto = 0\n",
        )
        .unwrap();
        fs::write(folder.path().join("system"), "").unwrap();
        Self { folder: folder.path().to_path_buf(), _goes_with_it: Some(folder) }
    }

    /// One that another process has made.
    pub(crate) fn at(folder: &Path) -> Self {
        Self { folder: folder.to_path_buf(), _goes_with_it: None }
    }

    pub(crate) fn path(&self, name: &str) -> PathBuf {
        // Git gives the real path; the temporary folder of macOS is behind a link, and that of Windows may have a short name.
        let folder = &self.folder;
        dunce::canonicalize(folder).unwrap().join(name)
    }

    pub(crate) fn boat(&self, name: &str) -> Boat {
        Boat { root: self.path(name), config: self.path("config"), system: self.path("system") }
    }

    /// A new repository without a commit.
    pub(crate) fn init(&self, name: &str, options: &[&str]) -> Boat {
        let boat = self.boat(name);
        fs::create_dir_all(&boat.root).unwrap();
        boat.git(&[&["init", "-q"][..], options].concat());
        boat
    }

    pub(crate) fn install(&self) -> Install {
        Install { system_config: Some(self.path("system")), global_config: Some(self.path("config")), ..Install::default() }
    }

    pub(crate) async fn git(&self) -> Git {
        Git::find(self.install()).await.unwrap()
    }

    /// Opens it, whatever it would start.
    pub(crate) async fn open(&self, boat: &Boat) -> Repository {
        open(&self.git().await, &boat.root).await
    }
}

pub(crate) async fn open(git: &Git, root: &Path) -> Repository {
    let found = Found::look(git, root).await.unwrap();
    let programs = found.programs().await.unwrap();
    let hash = programs.hash().to_owned();
    found.open(&programs, Some(&hash)).unwrap()
}

impl Boat {
    pub(crate) fn try_git(&self, arguments: &[impl AsRef<OsStr>]) -> Output {
        let mut command = Command::new("git");
        for (name, _) in std::env::vars_os().filter(|(name, _)| name.to_string_lossy().starts_with("GIT_")) {
            command.env_remove(name);
        }
        command
            .args(arguments)
            .current_dir(&self.root)
            .env("GIT_CONFIG_GLOBAL", &self.config)
            .env("GIT_CONFIG_SYSTEM", &self.system)
            .env("GIT_AUTHOR_DATE", "1700000000 +0100")
            .env("GIT_COMMITTER_DATE", "1700000000 +0100")
            .env("GIT_EDITOR", "true")
            .env("LC_ALL", "C")
            .output()
            .unwrap()
    }

    pub(crate) fn git(&self, arguments: &[&str]) -> String {
        let output = self.try_git(arguments);
        assert!(output.status.success(), "git {arguments:?}: {}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8_lossy(&output.stdout).trim_end().to_owned()
    }

    pub(crate) fn write(&self, name: &str, content: impl AsRef<[u8]>) {
        let file = self.root.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, content).unwrap();
    }

    pub(crate) fn commit(&self, message: &str) -> ObjectId {
        self.git(&["add", "--all"]);
        self.git(&["commit", "-q", "--allow-empty", "-m", message]);
        self.id("HEAD")
    }

    pub(crate) fn id(&self, revision: &str) -> ObjectId {
        ObjectId::parse(&self.git(&["rev-parse", revision])).unwrap()
    }

    pub(crate) fn git_dir(&self) -> PathBuf {
        self.root.join(".git")
    }
}

pub(crate) fn path(name: &str) -> RepoPath {
    RepoPath::new(name).unwrap()
}

pub(crate) fn object(id: &ObjectId) -> Revision {
    Revision::Object(id.clone())
}

pub(crate) fn exists(file: &Path) -> bool {
    file.symlink_metadata().is_ok()
}

pub(crate) fn branch(name: &str) -> BranchName {
    BranchName::new(name).unwrap()
}

pub(crate) fn text(summary: &str) -> CommitText {
    CommitText { summary: summary.into(), description: String::new(), co_authors: Vec::new() }
}

pub(crate) fn read(boat: &Boat, name: &str) -> String {
    String::from_utf8(fs::read(boat.root.join(name)).unwrap()).unwrap()
}

/// A trash like that of a system: a folder where things get other names.
pub(crate) fn trash(folder: PathBuf) -> impl Fn(Vec<PathBuf>) -> Pin<Box<dyn Future<Output = Trashed> + Send>> + Send + Sync + 'static {
    fs::create_dir_all(&folder).unwrap();
    let count = AtomicUsize::new(0);
    move |files| {
        for file in files {
            let number = count.fetch_add(1, Ordering::Relaxed);
            fs::rename(&file, folder.join(format!("{number}-{}", file.file_name().unwrap().to_string_lossy()))).unwrap();
        }
        Box::pin(async { Trashed::default() })
    }
}

/// A system without a trash.
pub(crate) fn no_trash(files: Vec<PathBuf>) -> Pin<Box<dyn Future<Output = Trashed> + Send>> {
    Box::pin(async { Trashed { stayed: files } })
}

/// The contents of all files below a folder, and where links lead; git's own left out.
pub(crate) fn contents(folder: &Path) -> Vec<Vec<u8>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let kind = entry.file_type().unwrap();
        if kind.is_file() {
            found.push(fs::read(entry.path()).unwrap());
        } else if kind.is_symlink() {
            found.push(fs::read_link(entry.path()).unwrap().into_os_string().into_encoded_bytes());
        } else if kind.is_dir() && entry.file_name() != ".git" {
            found.extend(contents(&entry.path()));
        }
    }
    found
}

pub(crate) async fn status(repository: &Repository) -> Status {
    repository.status(usize::MAX).await.unwrap().status
}

pub(crate) async fn changes(repository: &Repository, names: &[&str]) -> Vec<Change> {
    let status = status(repository).await;
    let find = |name: &&str| {
        status.changes.iter().find(|change| change.path == path(name)).unwrap_or_else(|| panic!("{name} has no change")).clone()
    };
    names.iter().map(find).collect()
}

/// A commit of whole files.
pub(crate) async fn request(repository: &Repository, summary: &str, names: &[&str]) -> CommitRequest {
    let files = changes(repository, names).await.iter().map(|change| Picked { file: Wanted::from(change), part: Part::Whole }).collect();
    let head = status(repository).await.head;
    let (on, seen) = (head.branch().cloned(), head.commit().cloned());
    CommitRequest { text: text(summary), files, looked: None, on, seen, amend: false, sign_off: false, hooks: true, empty: false }
}

pub(crate) async fn commit(repository: &Repository, summary: &str, names: &[&str]) -> Result<Committed, Failure> {
    let request = request(repository, summary, names).await;
    repository.commit(&request, &Control::default()).await
}

pub(crate) fn kind<T: std::fmt::Debug>(answer: Result<T, Failure>) -> FailureKind {
    answer.unwrap_err().kind
}

/// Lets a file that a test has just written run. A process that another thread starts meanwhile holds all files open that are being written here, until it is its own program, and
/// what is open for writing can't be started ("Text file busy"). So the file that runs is a copy that this process never had open.
#[cfg(unix)]
pub(crate) fn can_run(file: &Path) {
    let script = "cp \"$0\" \"$0.new\" && chmod 755 \"$0.new\" && mv \"$0.new\" \"$0\"";
    assert!(std::process::Command::new("sh").args(["-c", script]).arg(file).status().unwrap().success());
}

/// A hook of the repository. It has to be there before the repository is opened.
#[cfg(unix)]
pub(crate) fn hook(boat: &Boat, name: &str, script: &str) {
    let file = boat.git_dir().join("hooks").join(name);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, format!("#!/bin/sh\n{script}\n")).unwrap();
    can_run(&file);
}

/// A folder nobody may write in, until this is dropped. None for root, who may write everywhere.
#[cfg(unix)]
pub(crate) struct Shut(PathBuf);

#[cfg(unix)]
pub(crate) fn shut(folder: &Path) -> Option<Shut> {
    use std::os::unix::fs::PermissionsExt as _;
    fs::set_permissions(folder, fs::Permissions::from_mode(0o555)).unwrap();
    let shut = Shut(folder.to_path_buf());
    let probe = folder.join("probe");
    if fs::write(&probe, "").is_ok() {
        fs::remove_file(probe).unwrap();
        return None;
    }
    Some(shut)
}

#[cfg(unix)]
impl Drop for Shut {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(&self.0, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

/// The diff of a file and, for each hunk, the places of the lines with these texts.
pub(crate) async fn chosen(repository: &Repository, change: &Change, texts: &[&str]) -> (ReadDiff, Vec<Vec<usize>>) {
    let mut diffs = repository.diff(&Compared::WorkingTree, &Wanted::from(change), &DiffOptions::default()).await.unwrap();
    let diff = diffs.remove(0);
    let DiffContent::Text { hunks, .. } = &diff.file().content else { panic!("{diff:?}") };
    let is_chosen = |line: &DiffLine| line.kind != LineKind::Context && texts.iter().any(|text| line.bytes == text.as_bytes());
    let places = |hunk: &Hunk| (0..hunk.lines.len()).filter(|&place| is_chosen(&hunk.lines[place])).collect();
    let lines = hunks.iter().map(places).collect();
    (diff, lines)
}

/// What is there, without the reflog, which a `gc` empties.
pub(crate) struct State {
    /// The contents of files: on the disk, in the trash, in the index and in every object that a ref or a stash leads to.
    pub(crate) contents: BTreeSet<Vec<u8>>,
    /// Every object that a ref or a stash leads to.
    pub(crate) objects: HashSet<String>,
    /// The commits of the branches and of what is checked out.
    pub(crate) commits: Vec<String>,
}

/// `known` are contents that were read before; an object never changes.
pub(crate) fn look(boat: &Boat, trash: &Path, known: &mut HashMap<String, Vec<u8>>) -> State {
    let lines = |text: String| text.lines().map(|line| line.split(' ').next().unwrap().to_owned()).collect::<Vec<_>>();
    let is_born = boat.try_git(&["rev-parse", "--verify", "-q", "HEAD"]).status.success();
    let head: &[&str] = if is_born { &["HEAD"] } else { &[] };
    let commits = lines(boat.git(&[&["rev-list", "--branches"], head].concat()));
    // The stashes that are not the newest stand only in a log. Each is asked for by its place.
    let stashes = boat.git(&["stash", "list", "--format=%H"]);
    let from: Vec<&str> = ["rev-list", "--objects", "--all"].into_iter().chain(stashes.lines()).collect();
    let objects: HashSet<_> = lines(boat.git(&from)).into_iter().collect();
    let only = ["--filter=object:type=blob", "--filter-provided-objects"];
    let staged = boat.git(&["ls-files", "--stage"]).lines().map(|line| line.split(' ').nth(1).unwrap().to_owned()).collect::<Vec<_>>();
    let mut contents: BTreeSet<Vec<u8>> = contents(&boat.root).into_iter().chain(contents(trash)).collect();
    for id in lines(boat.git(&[&from[..], &only].concat())).into_iter().chain(staged) {
        let read = || boat.try_git(&["cat-file", "blob", &id]).stdout;
        contents.insert(known.entry(id.clone()).or_insert_with(read).clone());
    }
    State { contents, objects, commits }
}
