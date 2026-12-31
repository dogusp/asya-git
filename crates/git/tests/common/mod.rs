//! Real repositories in a temporary folder. Nothing of the user's own configuration reaches them.

#![allow(dead_code, reason = "each test file uses a part of it")]
#![allow(clippy::unwrap_used, clippy::panic, reason = "a failing step of a test is a failing test")]

use std::{
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use asya_for_git_git::{Found, Git, Install, Repository};
use asya_for_git_model::{ObjectId, RepoPath, Revision};
use tempfile::TempDir;

/// A folder with a configuration of its own, and repositories in it.
pub(crate) struct Harbour {
    folder: TempDir,
}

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
        Self { folder }
    }

    pub(crate) fn path(&self, name: &str) -> PathBuf {
        // Git gives the real path; the temporary folder of macOS is behind a link. On Windows the real path would have another form than that of Git.
        let folder = self.folder.path();
        if cfg!(windows) { folder.join(name) } else { folder.canonicalize().unwrap().join(name) }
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

    pub(crate) async fn git(&self) -> Git {
        let install = Install { system_config: Some(self.path("system")), global_config: Some(self.path("config")), ..Install::default() };
        Git::find(install).await.unwrap()
    }

    /// Opens it, whatever it would start.
    pub(crate) async fn open(&self, boat: &Boat) -> Repository {
        let found = Found::look(&self.git().await, &boat.root).await.unwrap();
        let programs = found.programs().await.unwrap();
        let hash = programs.hash().to_owned();
        found.open(&programs, Some(&hash)).unwrap()
    }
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
