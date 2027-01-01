//! A core over real repositories in a temporary folder. Nothing of the user's own reaches it: not their configuration, credential store, trash or
//! network.

#![allow(dead_code, unreachable_pub, reason = "each test file uses a part of it")]
#![allow(clippy::unwrap_used, clippy::panic, reason = "a failing step of a test is a failing test")]

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command as Process,
    sync::{Arc, Mutex},
    time::Duration,
};

use asya_for_git_auth::{Server, Web};
use asya_for_git_core::{Command, CommitOptions, Core, Done, Event, Install, Opening, Outcome, Parts, Repo, Shelf, Trash, Versions};
use asya_for_git_model::{BranchName, CommitText, Failure, RepoPath, ServiceKind};
use asya_for_git_services::Network;
use asya_for_git_store::Store;
use asya_for_git_system::{
    secrets::MemoryStore,
    trash::{Outcome as Trashed, Stayed, Went, Why},
};
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;

/// Nobody listens there.
const NOWHERE: &str = "http://127.0.0.1:9";

pub struct Yard {
    pub core: Core,
    pub store: Arc<Store>,
    pub secrets: Arc<MemoryStore>,
    pub events: Arc<Mutex<Vec<Event>>>,
    folder: TempDir,
}

/// With a trash that takes everything, or none.
pub fn yard() -> Yard {
    yard_with(NOWHERE, true)
}

pub fn yard_with(service: &str, has_trash: bool) -> Yard {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    fs::write(
        at("config"),
        "[user]\n\tname = Mara\n\temail = mara@boats.example\n[init]\n\tdefaultBranch = main\n[commit]\n\tgpgSign = false\n\
         [core]\n\tautocrlf = false\n\texcludesFile = none\n\tattributesFile = none\n[protocol \"file\"]\n\tallow = always\n[gc]\n\tauto = 0\n",
    )
    .unwrap();
    fs::write(at("system"), "").unwrap();
    fs::create_dir(at("trash")).unwrap();
    let store = Arc::new(Store::open(&at("settings"), &at("state")).unwrap().store);
    let (secrets, events) = (Arc::new(MemoryStore::new()), Arc::<Mutex<Vec<Event>>>::default());
    let heard = Arc::clone(&events);
    let install = Install { system_config: Some(at("system")), global_config: Some(at("config")), ..Install::default() };
    let second = Duration::from_millis(5);
    let servers = [ServiceKind::GitHub, ServiceKind::GitLab].into_iter().filter_map(Server::public);
    let core = Core::new(Parts {
        store: Shelf::from(Arc::clone(&store)),
        install,
        helper: None,
        secrets: Arc::clone(&secrets) as Arc<dyn asya_for_git_system::secrets::SecretStore>,
        web: Web::stand_in(servers, service, second).unwrap(),
        network: Network::stand_in(service, second).unwrap(),
        versions: Versions::new().unwrap(),
        trash: trash(has_trash.then(|| at("trash"))),
        tell: Arc::new(move |event| heard.lock().unwrap().push(event)),
    });
    Yard { core, store, secrets, events, folder }
}

fn trash(folder: Option<PathBuf>) -> Trash {
    Arc::new(move |paths| {
        let mut outcome = Trashed::default();
        for path in paths {
            match &folder {
                Some(folder) => {
                    let number = fs::read_dir(folder).unwrap().count();
                    let now = folder.join(format!("{number}-{}", path.file_name().unwrap().to_string_lossy()));
                    fs::rename(&path, &now).unwrap();
                    outcome.went.push(Went { path, now: Some(now) });
                }
                None => outcome.stayed.push(Stayed { path, why: Why::NoTrash }),
            }
        }
        Box::pin(async { outcome })
    })
}

impl Yard {
    pub fn path(&self, name: &str) -> PathBuf {
        let folder = self.folder.path();
        if cfg!(windows) { folder.join(name) } else { folder.canonicalize().unwrap().join(name) }
    }

    /// `git` as in a terminal.
    pub fn git(&self, folder: &Path, arguments: &[&str]) -> String {
        let mut command = Process::new("git");
        for (name, _) in std::env::vars_os().filter(|(name, _)| name.to_string_lossy().starts_with("GIT_")) {
            command.env_remove(name);
        }
        let output = command
            .args(arguments)
            .current_dir(folder)
            .env("GIT_CONFIG_GLOBAL", self.path("config"))
            .env("GIT_CONFIG_SYSTEM", self.path("system"))
            .env("LC_ALL", "C")
            .output()
            .unwrap();
        assert!(output.status.success(), "git {arguments:?}: {}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8_lossy(&output.stdout).trim_end().to_owned()
    }

    /// A repository with one commit of these files.
    pub fn boat(&self, name: &str, files: &[(&str, &str)]) -> PathBuf {
        let root = self.path(name);
        fs::create_dir_all(&root).unwrap();
        self.git(&root, &["init", "-q"]);
        for (file, content) in files {
            fs::write(root.join(file), content).unwrap();
        }
        self.git(&root, &["add", "--all"]);
        self.git(&root, &["commit", "-q", "--allow-empty", "-m", "first"]);
        root
    }

    /// Opens it, agreeing to whatever it would start.
    pub async fn open(&self, root: &Path) -> Repo {
        let id = self.core.add(root).await.unwrap();
        match self.core.open(id).await.unwrap() {
            Opening::Ready(repo) => repo,
            Opening::Trust(question) => {
                self.core.trust(&question);
                let Opening::Ready(repo) = self.core.open(id).await.unwrap() else { panic!("it was agreed to") };
                repo
            }
        }
    }

    pub fn heard(&self, event: &Event) -> bool {
        self.events.lock().unwrap().contains(event)
    }
}

pub async fn run(repo: &Repo, command: Command) -> Result<Outcome, Failure> {
    repo.run(command, CancellationToken::new()).await
}

pub async fn done(repo: &Repo, command: Command) -> Done {
    match run(repo, command).await.unwrap() {
        Outcome::Done(done) => done,
        Outcome::Ask(ask) => panic!("{ask:?}"),
    }
}

pub fn commit(summary: &str) -> Command {
    let text = CommitText { summary: summary.into(), ..CommitText::default() };
    Command::Commit(text, CommitOptions::default())
}

pub fn path(name: &str) -> RepoPath {
    RepoPath::new(name).unwrap()
}

pub fn branch(name: &str) -> BranchName {
    BranchName::new(name).unwrap()
}
