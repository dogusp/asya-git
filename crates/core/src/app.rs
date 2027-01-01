//! The app as a whole: the list of repositories, opening one, which `git` runs, and the end.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};

use asya_for_git_auth::Accounts;
use asya_for_git_git::{CloneRequest, Control, Found, Git, Install, NewRepository, Program, Programs, Repository, Starts};
use asya_for_git_helper::{Desk, Ssh};
use asya_for_git_model::{AccountId, Failure, FailureKind, RepositoryId, Transport};
use asya_for_git_services::Service;
use asya_for_git_store::{Moment, SavedRepository};
use tokio::{
    sync::mpsc,
    time::{Instant, timeout},
};
use tokio_util::{sync::CancellationToken, task::TaskTracker};

use crate::{
    Event, Parts, Reply, Repo,
    command::Note,
    list::{self, Facts, Marks, RepositoryGroup},
    lock,
    questions::{self, Questions},
    services,
};

/// News of progress come at most this often.
pub(crate) const PROGRESS: Duration = Duration::from_millis(100);

/// The whole app but its window. Copies are cheap and are the same one. Everything runs inside a Tokio runtime.
#[derive(Clone)]
pub struct Core(pub(crate) Arc<Inner>);

pub(crate) struct Inner {
    pub(crate) parts: Parts,
    pub(crate) accounts: Arc<Accounts>,
    pub(crate) questions: Mutex<Questions>,
    pub(crate) facts: Mutex<HashMap<RepositoryId, Facts>>,
    pub(crate) services: Mutex<HashMap<AccountId, Arc<dyn Service>>>,
    /// Repositories for which the user named a folder of this computer as the remote.
    pub(crate) folders: Mutex<HashSet<RepositoryId>>,
    /// What writes. It is waited for at the end.
    pub(crate) writes: TaskTracker,
    pub(crate) repos: Mutex<HashMap<RepositoryId, Repo>>,
    /// The choice of the settings it was found for, and what was found.
    git: tokio::sync::Mutex<Option<(Option<PathBuf>, Git)>>,
    desk: OnceLock<Option<Desk>>,
}

/// What opening a repository gave.
#[derive(Clone)]
pub enum Opening {
    /// It is open.
    Ready(Repo),
    /// The user has to agree first. Nothing of it was started.
    Trust(TrustQuestion),
}

/// What a repository would start or loosen, for the dialog "Do you trust this repository?".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustQuestion {
    /// The repository.
    pub repository: RepositoryId,
    /// Its folder.
    pub folder: PathBuf,
    /// Each of them.
    pub programs: Vec<Program>,
    /// Stands for exactly this list: for [`Core::trust`].
    pub hash: String,
}

/// A repository that came into the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Added {
    /// It.
    pub id: RepositoryId,
    /// What the user has to know: its first commit could not be made.
    pub note: Option<Note>,
}

/// The engine's repository, and whether its own configuration has a say in whose certificates are believed.
#[derive(Clone)]
pub(crate) struct Engine {
    pub(crate) repository: Repository,
    /// Then our sign-in is not given to it, whatever the user agreed to (docs/ARCHITECTURE.md §6).
    pub(crate) loosens: bool,
}

pub(crate) enum Way {
    Open(Engine),
    Trust(TrustQuestion),
}

impl Core {
    /// From its parts. Nothing is read or reached yet.
    #[must_use]
    pub fn new(parts: Parts) -> Self {
        let accounts = Arc::new(Accounts::new(parts.web.clone(), Arc::clone(&parts.secrets)));
        Self(Arc::new(Inner {
            parts,
            accounts,
            questions: Mutex::default(),
            facts: Mutex::default(),
            services: Mutex::default(),
            folders: Mutex::default(),
            writes: TaskTracker::new(),
            repos: Mutex::default(),
            git: tokio::sync::Mutex::default(),
            desk: OnceLock::new(),
        }))
    }

    /// The `git` that runs, for the settings. It is looked for again when the user chose another.
    ///
    /// # Errors
    /// `GitMissing` or `GitTooOld`.
    pub async fn git(&self) -> Result<Git, Failure> {
        self.0.git().await
    }

    /// Looks for `git` once more: it was installed meanwhile.
    ///
    /// # Errors
    /// As in [`Core::git`].
    pub async fn look_for_git_again(&self) -> Result<Git, Failure> {
        *self.0.git.lock().await = None;
        self.0.git().await
    }

    /// The list of repositories with `text` in them, by service and owner.
    #[must_use]
    pub fn repositories(&self, text: &str) -> Vec<RepositoryGroup> {
        let with_marks = self.0.parts.store.settings().advanced.state_in_list;
        list::grouped(self.0.parts.store.state().repositories(), &lock(&self.0.facts), text, with_marks)
    }

    /// The one that was open last, for the start.
    #[must_use]
    pub fn last_opened(&self) -> Option<RepositoryId> {
        self.0.parts.store.state().last_opened()
    }

    /// Puts the repository of a folder into the list: the folder itself or one above it. Nothing of it is started.
    ///
    /// # Errors
    /// `RepositoryGone` if there is none: creating one is offered then. `OwnedByOther`; `Unknown` for one without files of its own.
    pub async fn add(&self, folder: &Path) -> Result<RepositoryId, Failure> {
        let found = Found::look(&self.0.git().await?, folder).await?;
        let layout = found.layout();
        let Some(root) = layout.root.clone().filter(|_| !layout.elsewhere).or_else(|| layout.elsewhere.then(|| folder.to_owned())) else {
            return Err(Failure::with_details(FailureKind::Unknown, "This repository has no files of its own (it is a bare one)."));
        };
        // The Git folder of the main worktree lies in it, unless somebody put it elsewhere.
        let main = layout.common_dir.parent().filter(|_| layout.linked && layout.common_dir.ends_with(".git")).map(Path::to_owned);
        let id = self.0.parts.store.change_state(|state| {
            let id = state.add_repository(&root);
            if let Some(saved) = state.repository_mut(id) {
                saved.missing = false;
                saved.main_worktree = main;
            }
            id
        });
        (self.0.parts.tell)(Event::List);
        Ok(id)
    }

    /// Makes a new repository and puts it into the list.
    ///
    /// # Errors
    /// `Exists` if the folder is one already: adding it is offered then.
    pub async fn create(&self, new: NewRepository, stop: CancellationToken) -> Result<Added, Failure> {
        let git = self.0.git().await?;
        let control = Control { cancel: stop, ..Control::default() };
        let created = self.written(async move { git.create_repository(&new, &control).await }).await?;
        let text = "The repository is there, but its first commit could not be made. Its files are open changes.".to_owned();
        let note = created.no_commit.map(|failure| Note { text, failure: Some(failure) });
        Ok(Added { id: self.add(&created.folder).await?, note })
    }

    /// Clones a repository and puts it into the list. How far it is comes as [`Event::Cloning`] with `number`. `account` is the one whose list it was
    /// chosen from; for a typed address it is found by its host.
    ///
    /// # Errors
    /// `Exists` if something is in the folder, `SignIn`, `NotFound`, `Offline`… Nothing is left behind then.
    pub async fn clone_repository(
        &self,
        number: u64,
        request: CloneRequest,
        account: Option<AccountId>,
        stop: CancellationToken,
    ) -> Result<RepositoryId, Failure> {
        let git = self.0.git().await?;
        let accounts: Vec<_> = self.0.parts.store.state().accounts().iter().map(|saved| saved.account.clone()).collect();
        let account = account.or_else(|| services::account_for(None, std::slice::from_ref(&request.address), &accounts));
        let ssh = git.ssh_version().await.map_or(Ssh::Missing, |text| Ssh::read(&text));
        let attended = questions::attend(&self.0, &git, None, account.clone(), vec![request.address.clone()], ssh, true)?;
        let (sender, mut progress) = mpsc::unbounded_channel();
        let control = Control {
            cancel: stop,
            progress: Some(sender),
            asking: attended.as_ref().map(|attended| attended.asking.clone()),
            folders: false,
        };
        let is_folder = request.address.transport() == Transport::Local;
        let tell = Arc::clone(&self.0.parts.tell);
        let folder = self
            .written(async move {
                let _attended = attended;
                let mut work = std::pin::pin!(git.clone_repository(&request, &control));
                let mut told: Option<Instant> = None;
                loop {
                    tokio::select! {
                        folder = &mut work => break folder,
                        Some(progress) = progress.recv() => {
                            if told.is_none_or(|told| told.elapsed() >= PROGRESS) {
                                told = Some(Instant::now());
                                tell(Event::Cloning(number, progress));
                            }
                        }
                    }
                }
            })
            .await?;
        let id = self.add(&folder).await?;
        if is_folder {
            lock(&self.0.folders).insert(id);
        }
        if let Some(account) = account {
            self.0.parts.store.change_state(|state| {
                if let Some(saved) = state.repository_mut(id) {
                    saved.account = Some(account.into());
                }
            });
        }
        Ok(id)
    }

    /// Runs what writes to its end, even if whoever asked is gone.
    async fn written<A: Send + 'static>(&self, work: impl Future<Output = Result<A, Failure>> + Send + 'static) -> Result<A, Failure> {
        self.0.writes.spawn(work).await.map_err(|error| fell(&error))?
    }

    /// Takes a repository from the list. Its folder stays; moving that to the trash too is [`Core::trash_folder`].
    pub fn remove(&self, id: RepositoryId) {
        if let Some(repo) = lock(&self.0.repos).remove(&id) {
            repo.stop();
        }
        self.0.parts.store.change_state(|state| state.remove_repository(id));
        lock(&self.0.facts).remove(&id);
        (self.0.parts.tell)(Event::List);
    }

    /// Moves the folder of a repository to the trash and takes it from the list.
    ///
    /// # Errors
    /// `NoTrash` if it did not go: it stays in the list then.
    pub async fn trash_folder(&self, id: RepositoryId) -> Result<(), Failure> {
        let folder = self.0.saved(id)?.folder;
        // Nothing of it is read or watched while it goes.
        if let Some(repo) = lock(&self.0.repos).remove(&id) {
            repo.stop();
        }
        let trash = Arc::clone(&self.0.parts.trash);
        let outcome = self.written(async move { Ok(trash(vec![folder]).await) }).await?;
        match outcome.stayed.first() {
            Some(stayed) => Err(Failure::with_details(FailureKind::NoTrash, stayed.why.to_string())),
            None => {
                self.remove(id);
                Ok(())
            }
        }
    }

    /// Gives a repository another name in this app; none gives it that of its folder again.
    pub fn rename(&self, id: RepositoryId, alias: Option<&str>) {
        let alias = alias.map(str::trim).filter(|alias| !alias.is_empty()).map(str::to_owned);
        self.0.change_saved(id, |saved| saved.alias = alias);
        (self.0.parts.tell)(Event::List);
    }

    /// The folder of a missing repository is here now.
    ///
    /// # Errors
    /// `RepositoryGone` if there is no repository in it.
    pub async fn locate(&self, id: RepositoryId, folder: &Path) -> Result<(), Failure> {
        let found = Found::look(&self.0.git().await?, folder).await?;
        let root = found.layout().root.clone().unwrap_or_else(|| folder.to_owned());
        self.0.change_saved(id, |saved| {
            saved.folder = root;
            saved.last_worktree = None;
            saved.main_worktree = None;
            saved.missing = false;
        });
        (self.0.parts.tell)(Event::List);
        Ok(())
    }

    /// Opens a repository, in the worktree that was chosen last. Whoever has another one open leaves that with [`Repo::leave`].
    ///
    /// # Errors
    /// `RepositoryGone`: it is marked as missing then. `OwnedByOther`, `GitMissing`…
    pub async fn open(&self, id: RepositoryId) -> Result<Opening, Failure> {
        let engine = match self.0.way_to(id).await? {
            Way::Open(engine) => engine,
            Way::Trust(question) => return Ok(Opening::Trust(question)),
        };
        self.0.parts.store.change_state(|state| state.open_repository(id, Moment::now()));
        if let Some(before) = lock(&self.0.repos).remove(&id) {
            before.stop();
        }
        let repo = Repo::begin(Arc::clone(&self.0), id, engine).await;
        lock(&self.0.repos).insert(id, repo.clone());
        (self.0.parts.tell)(Event::List);
        Ok(Opening::Ready(repo))
    }

    /// Goes to another worktree of a repository: remembers it and opens it. The `Repo` that was open before is left.
    ///
    /// # Errors
    /// As in [`Core::open`]. If the folder is gone, the repository's own is opened.
    pub async fn open_worktree(&self, id: RepositoryId, folder: &Path) -> Result<Opening, Failure> {
        self.0.change_saved(id, |saved| saved.last_worktree = Some(folder.to_owned()));
        self.open(id).await
    }

    /// The user agrees to what a [`TrustQuestion`] listed, and to nothing else. Then it is opened again.
    pub fn trust(&self, question: &TrustQuestion) {
        self.0.change_saved(question.repository, |saved| saved.give_trust(question.hash.clone(), Moment::now()));
    }

    /// Looks at every repository of the list, one after the other: whether it is there, where it comes from, and what its marks are. Nothing that the
    /// user has not agreed to is started. It may be dropped at any time.
    pub async fn look_at_all(&self) {
        let ids: Vec<_> = self.0.parts.store.state().repositories().iter().map(SavedRepository::id).collect();
        for id in ids {
            if lock(&self.0.repos).contains_key(&id) {
                continue;
            }
            if let Ok(Way::Open(engine)) = self.0.way_to(id).await {
                let remote = engine.repository.remotes().await.ok().and_then(|all| {
                    let origin = all.iter().position(|remote| remote.name.to_string() == "origin").unwrap_or(0);
                    all.into_iter().nth(origin)?.fetch
                });
                let marks = if self.0.parts.store.settings().advanced.state_in_list { marks(&engine.repository).await } else { None };
                lock(&self.0.facts).insert(id, Facts { remote, marks });
            }
            (self.0.parts.tell)(Event::List);
        }
    }

    /// Answers a question of `git` or `ssh`, [`Event::Asked`].
    pub async fn answer(&self, number: u64, reply: Reply) {
        questions::answer(&self.0, number, reply).await;
    }

    /// The end of the app, for `ending::before_end`: what writes was told to stop already and is waited for, then the sign-ins are settled. Each has a
    /// limit, so that neither a service nor a keyring holds the end up.
    pub async fn settle(&self) {
        const LIMIT: Duration = Duration::from_secs(4);
        let repos: Vec<_> = lock(&self.0.repos).drain().map(|(_, repo)| repo).collect();
        repos.iter().for_each(Repo::stop);
        self.0.writes.close();
        if timeout(LIMIT, self.0.writes.wait()).await.is_err() {
            tracing::error!("something that writes did not end in time");
        }
        if timeout(LIMIT, self.0.accounts.settle()).await.is_err() {
            tracing::warn!("the sign-ins were not settled in time");
        }
    }
}

/// A task that writes fell over: a mistake of ours. What it did is in the repository.
pub(crate) fn fell(error: &tokio::task::JoinError) -> Failure {
    tracing::error!(%error, "what wrote fell over");
    Failure::with_details(FailureKind::Unknown, "Asya for Git made a mistake. Look at the repository before you go on.")
}

pub(crate) async fn marks(repository: &Repository) -> Option<Marks> {
    let status = repository.status(1).await.ok()?.status;
    let (ahead, behind) = status.upstream.as_ref().map_or((0, 0), |upstream| (upstream.ahead, upstream.behind));
    Some(Marks { has_changes: !status.is_clean(), ahead, behind })
}

/// Whether the repository has a say in who is believed: a check that is switched off, certificates of its own, a proxy or a fixed address.
fn loosens(programs: &Programs) -> bool {
    programs.list().iter().any(|program| match &program.starts {
        Starts::Loosens { key, .. } => key.to_lowercase().starts_with("http."),
        _ => false,
    })
}

impl Inner {
    pub(crate) async fn git(&self) -> Result<Git, Failure> {
        let choice = self.parts.store.settings().git.program.clone();
        let mut known = self.git.lock().await;
        if let Some((of, git)) = &*known
            && *of == choice
        {
            return Ok(git.clone());
        }
        let install = match &choice {
            // What belongs to the one that came with the app fits no other.
            Some(program) => Install {
                program: Some(program.clone()),
                global_config: self.parts.install.global_config.clone(),
                of_the_user: self.parts.install.of_the_user.clone(),
                ..Install::default()
            },
            None => self.parts.install.clone(),
        };
        let git = Git::find(install).await?;
        *known = Some((choice, git.clone()));
        Ok(git)
    }

    /// Where `git` asks. None if the system gives no door, which is told in the log once.
    pub(crate) fn desk(&self) -> Option<&Desk> {
        let open = || Desk::open().inspect_err(|error| tracing::error!(%error, "git can't ask for a sign-in")).ok();
        self.desk.get_or_init(open).as_ref()
    }

    pub(crate) fn saved(&self, id: RepositoryId) -> Result<SavedRepository, Failure> {
        let saved = self.parts.store.state().repository(id).cloned();
        saved.ok_or_else(|| Failure::new(FailureKind::RepositoryGone(PathBuf::new())))
    }

    pub(crate) fn change_saved(&self, id: RepositoryId, change: impl FnOnce(&mut SavedRepository)) {
        self.parts.store.change_state(|state| state.repository_mut(id).map(change));
    }

    /// Finds the repository and whether the user agreed to what it would start.
    pub(crate) async fn way_to(&self, id: RepositoryId) -> Result<Way, Failure> {
        let saved = self.saved(id)?;
        let git = self.git().await?;
        // A worktree can be gone while the repository is there.
        let worktree = saved.last_worktree.clone().filter(|folder| *folder != saved.folder);
        let found = match worktree {
            Some(folder) => match Found::look(&git, &folder).await {
                Ok(found) => Ok(found),
                Err(_) => Found::look(&git, &saved.folder).await,
            },
            None => Found::look(&git, &saved.folder).await,
        };
        let is_missing = matches!(&found, Err(failure) if matches!(failure.kind, FailureKind::RepositoryGone(_)));
        if is_missing != saved.missing {
            self.change_saved(id, |saved| saved.missing = is_missing);
            (self.parts.tell)(Event::List);
        }
        let found = found?;
        let programs = found.programs().await?;
        if !programs.is_empty() && !saved.trusts(programs.hash()) {
            let folder = saved.folder;
            let hash = programs.hash().to_owned();
            return Ok(Way::Trust(TrustQuestion { repository: id, folder, programs: programs.list().to_vec(), hash }));
        }
        let loosens = loosens(&programs);
        let repository = found.open(&programs, Some(programs.hash()))?;
        Ok(Way::Open(Engine { repository, loosens }))
    }
}
