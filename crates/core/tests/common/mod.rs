//! A core over real repositories in a temporary folder. Nothing of the user's own reaches it: not their configuration, credential store, trash or
//! network.

#![allow(dead_code, unreachable_pub, reason = "each test file uses a part of it")]
#![allow(clippy::unwrap_used, clippy::panic, reason = "a failing step of a test is a failing test")]

use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::Command as Process,
    sync::{Arc, Mutex},
    time::Duration,
};

use asya_for_git_auth::{Server, Web};
use asya_for_git_core::{Command, CommitOptions, Core, Done, Event, Install, Opening, Outcome, Parts, Repo, Shelf, Trash, Versions};
use asya_for_git_model::{Account, AccountId, BranchName, CommitText, Failure, Host, RepoPath, ServiceKind};
use asya_for_git_services::Network;
use asya_for_git_store::Store;
use asya_for_git_system::{
    secrets::{MemoryStore, SecretStore as _},
    trash::{Outcome as Trashed, Stayed, Went, Why},
};
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;

/// Nobody listens there.
const NOWHERE: &str = "http://127.0.0.1:9";

/// What a test may have otherwise than all others.
pub struct Setting<'a> {
    /// What stands in for the services.
    pub service: &'a str,
    /// Without one, nothing goes to the trash.
    pub has_trash: bool,
    /// The program that git and ssh ask with.
    pub helper: Option<PathBuf>,
    /// Variables that git gets.
    pub of_the_user: Vec<(String, Option<OsString>)>,
}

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
    yard_of(&Setting { service, has_trash, helper: None, of_the_user: Vec::new() })
}

pub fn yard_of(setting: &Setting<'_>) -> Yard {
    yard_at(setting, Versions::new().unwrap())
}

/// `versions`: where a newer version is looked for.
pub fn yard_at(setting: &Setting<'_>, versions: Versions) -> Yard {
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
    begun(folder, setting, Arc::new(MemoryStore::new()), versions)
}

/// The app starts over what stands in this folder.
fn begun(folder: TempDir, setting: &Setting<'_>, secrets: Arc<MemoryStore>, versions: Versions) -> Yard {
    let at = |name: &str| folder.path().join(name);
    let store = Arc::new(Store::open(&at("settings"), &at("state")).unwrap().store);
    let events = Arc::<Mutex<Vec<Event>>>::default();
    let heard = Arc::clone(&events);
    let install = Install {
        system_config: Some(at("system")),
        global_config: Some(at("config")),
        of_the_user: setting.of_the_user.clone(),
        ..Install::default()
    };
    let second = Duration::from_millis(5);
    let servers = [ServiceKind::GitHub, ServiceKind::GitLab].into_iter().filter_map(Server::public);
    let core = Core::new(Parts {
        store: Shelf::from(Arc::clone(&store)),
        install,
        helper: setting.helper.clone(),
        secrets: Arc::clone(&secrets) as Arc<dyn asya_for_git_system::secrets::SecretStore>,
        web: Web::stand_in(servers, setting.service, second).unwrap(),
        network: Network::stand_in(setting.service, second).unwrap(),
        versions,
        trash: trash(setting.has_trash.then(|| at("trash"))),
        tell: Arc::new(move |event| heard.lock().unwrap().push(event)),
    });
    Yard { core, store, secrets, events, folder }
}

/// Windows moves and deletes no folder that a program runs in, as git does for a moment after something was opened. A user would try it again.
pub fn patiently(mut act: impl FnMut() -> std::io::Result<()>) {
    for _ in 0..1000 {
        match act() {
            // `ERROR_ACCESS_DENIED`, `ERROR_SHARING_VIOLATION`, `ERROR_DIR_NOT_EMPTY`
            Err(error) if cfg!(windows) && matches!(error.raw_os_error(), Some(5 | 32 | 145)) => {
                std::thread::sleep(Duration::from_millis(10));
            }
            done => return done.unwrap(),
        }
    }
    act().unwrap();
}

fn trash(folder: Option<PathBuf>) -> Trash {
    Arc::new(move |paths| {
        let mut outcome = Trashed::default();
        for path in paths {
            match &folder {
                Some(folder) => {
                    let number = fs::read_dir(folder).unwrap().count();
                    let now = folder.join(format!("{number}-{}", path.file_name().unwrap().to_string_lossy()));
                    patiently(|| fs::rename(&path, &now));
                    outcome.went.push(Went { path, now: Some(now) });
                }
                None => outcome.stayed.push(Stayed { path, why: Why::NoTrash }),
            }
        }
        Box::pin(async { outcome })
    })
}

impl Yard {
    /// The app ends and starts again. Only what it wrote is there then, and the credential store.
    pub async fn again(self) -> Self {
        self.core.settle().await;
        self.store.settle().await.unwrap();
        let Self { core, store, secrets, events, folder } = self;
        // The folder has no second store while the first one is there.
        let gone = Arc::downgrade(&store);
        drop((core, store, events));
        let ended = async {
            while gone.strong_count() > 0 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(20), ended).await.unwrap();
        let setting = Setting { service: NOWHERE, has_trash: true, helper: None, of_the_user: Vec::new() };
        begun(folder, &setting, secrets, Versions::new().unwrap())
    }

    pub fn path(&self, name: &str) -> PathBuf {
        let folder = self.folder.path();
        dunce::canonicalize(folder).unwrap().join(name)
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
        let said = [&output.stdout[..], &output.stderr[..]].concat();
        assert!(output.status.success(), "git {arguments:?}: {}", String::from_utf8_lossy(&said));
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

    /// Waits until this is so.
    pub async fn until(&self, mut is_so: impl FnMut() -> bool) {
        let so = async {
            while !is_so() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        assert!(tokio::time::timeout(Duration::from_secs(20), so).await.is_ok(), "{:?}", self.events.lock().unwrap());
    }

    /// Adds to the user's configuration of git.
    pub fn configure(&self, text: &str) {
        let file = self.path("config");
        let before = fs::read_to_string(&file).unwrap();
        fs::write(file, before + text).unwrap();
    }

    pub fn heard(&self, event: &Event) -> bool {
        self.events.lock().unwrap().contains(event)
    }
}

/// Mara is signed in at github.com from now on, for which the stand-in answers.
pub async fn sign_in(yard: &Yard) -> AccountId {
    sign_in_as(yard, "7", "mara", "first-access").await
}

/// The same for somebody with this number and name, whose questions bear this made-up token.
pub async fn sign_in_as(yard: &Yard, user: &str, login: &str, access: &str) -> AccountId {
    let id = AccountId { service: ServiceKind::GitHub, host: Host::parse("github.com").unwrap(), user: user.into() };
    let secret = serde_json::json!({
        "version": 1, "login": login, "access": access, "refresh": null, "ends": null, "life": null,
        "client": "made-up-client-id", "client_secret": null, "redirect": null
    });
    yard.secrets.write(&format!("github:github.com:{user}"), "a test", &secret.to_string().into()).await.unwrap();
    let account = Account { id: id.clone(), login: login.into(), name: login.into(), emails: Vec::new(), avatar: None };
    yard.store.change_state(|state| state.put_account(account));
    id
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

/// Lets a file that a test has just written run. A process that another thread starts meanwhile holds all files open that are being written here, until it is its own program, and
/// what is open for writing can't be started ("Text file busy"). So the file that runs is a copy that this process never had open.
#[cfg(unix)]
pub fn can_run(file: &Path) {
    let script = "cp \"$0\" \"$0.new\" && chmod 755 \"$0.new\" && mv \"$0.new\" \"$0\"";
    assert!(std::process::Command::new("sh").args(["-c", script]).arg(file).status().unwrap().success());
}

/// Puts a hook into a repository. It starts only after it was agreed to, which [`Yard::open`] does for what is there by then.
#[cfg(unix)]
pub fn hook(root: &Path, name: &str, script: &str) {
    let file = root.join(".git/hooks").join(name);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, format!("#!/bin/sh\n{script}\n")).unwrap();
    can_run(&file);
}
