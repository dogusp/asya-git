//! The app as a whole: the list of repositories, opening one, which `git` runs, and the end.

use std::{
    collections::HashMap,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};

use asya_for_git_auth::Accounts;
use asya_for_git_git::{CloneRequest, Control, Found, Git, Install, Layout, NewRepository, Program, Programs, Repository, Starts};
use asya_for_git_helper::{Desk, Ssh};
use asya_for_git_model::{AccountId, Failure, FailureKind, RemoteAddress, RepositoryId, Transport};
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
    faces::Faces,
    list::{self, Facts, Marks, RepositoryGroup},
    lock,
    questions::{self, Questions},
    selection::Selection,
    services,
    turns::Turns,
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
    /// What writes. It is waited for at the end.
    pub(crate) writes: TaskTracker,
    pub(crate) repos: Mutex<HashMap<RepositoryId, Repo>>,
    gates: Mutex<HashMap<RepositoryId, Gates>>,
    /// What is chosen for the next commit in each folder, as long as the app runs. What the user took out must not come back because they looked at another
    /// repository.
    pub(crate) selections: Mutex<HashMap<(RepositoryId, PathBuf), Arc<Selection>>>,
    pub(crate) faces: Mutex<Faces>,
    /// The choice of the settings it was found for, and what was found.
    git: tokio::sync::Mutex<Option<(Option<PathBuf>, Git)>>,
    desk: OnceLock<Option<Desk>>,
}

/// Who may do something to a repository, one after the other. They outlast a [`Repo`], as it can be opened again while a command still runs.
#[derive(Clone, Default)]
pub(crate) struct Gates {
    pub(crate) writes: Turns,
    opens: Arc<tokio::sync::Mutex<()>>,
}

/// Stops a [`Repo`] whose opening was given up.
struct Unfinished(Option<Repo>);

impl Drop for Unfinished {
    fn drop(&mut self) {
        if let Some(repo) = &self.0 {
            repo.stop();
        }
    }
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
    /// The folder that was to be opened: that of the repository or of a worktree.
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
    /// The `.git` in its folder. Without it git would find the repository around that folder, if there is one.
    mark: Option<PathBuf>,
    /// Then our sign-in is not given to it, whatever the user agreed to (docs/ARCHITECTURE.md §6).
    pub(crate) loosens: bool,
}

impl Engine {
    /// Whether its folder still is the one that was opened.
    pub(crate) async fn is_there(&self) -> Result<(), Failure> {
        let Some(mark) = &self.mark else { return Ok(()) };
        match tokio::fs::symlink_metadata(mark).await {
            Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
                Err(Failure::new(FailureKind::RepositoryGone(mark.parent().unwrap_or(mark).to_owned())))
            }
            _ => Ok(()),
        }
    }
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
            writes: TaskTracker::new(),
            repos: Mutex::default(),
            gates: Mutex::default(),
            selections: Mutex::default(),
            faces: Mutex::default(),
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
        let account = account.or_else(|| services::account_for(None, std::slice::from_ref(&request.address), &self.accounts()));
        let address = request.address.clone();
        let is_folder = address.transport() == Transport::Local;
        let folder = self.clone_into(number, request, account.clone(), stop).await?;
        let id = self.add(&folder).await?;
        self.0.change_saved(id, |saved| {
            saved.remote = Some(address);
            saved.folder_remotes |= is_folder;
            if let Some(account) = account {
                saved.account = Some(account.into());
            }
        });
        Ok(id)
    }

    /// The clone alone. The list knows nothing of it yet.
    async fn clone_into(
        &self,
        number: u64,
        request: CloneRequest,
        account: Option<AccountId>,
        stop: CancellationToken,
    ) -> Result<PathBuf, Failure> {
        let git = self.0.git().await?;
        let ssh = git.ssh_version().await.map_or(Ssh::Missing, |text| Ssh::read(&text));
        let attended = questions::attend(&self.0, &git, None, account, vec![request.address.clone()], ssh, true)?;
        let (sender, mut progress) = mpsc::unbounded_channel();
        let control = Control {
            cancel: stop,
            progress: Some(sender),
            lines: None,
            asking: attended.as_ref().map(|attended| attended.asking.clone()),
            folders: false,
            submodules: true,
            tidies: true,
        };
        let tell = Arc::clone(&self.0.parts.tell);
        let address = request.address.clone();
        self.written(async move {
            let mut work = std::pin::pin!(git.clone_repository(&request, &control));
            let mut told: Option<Instant> = None;
            let folder = loop {
                tokio::select! {
                    folder = &mut work => break folder,
                    Some(progress) = progress.recv() => {
                        if told.is_none_or(|told| told.elapsed() >= PROGRESS) {
                            told = Some(Instant::now());
                            tell(Event::Cloning(number, progress));
                        }
                    }
                }
            };
            if let Some(attended) = attended {
                attended.finish().await;
            }
            folder.map_err(|failure| questions::compared(failure, std::slice::from_ref(&address)))
        })
        .await
    }

    /// Clones a repository of the list again whose folder is gone: from where it was cloned before, into the same folder. Its name here and what was chosen for it
    /// stay. Progress and failures are those of [`Core::clone_repository`].
    ///
    /// # Errors
    /// `NotFound` if nobody knows where it came from, `Exists` if there is something in the folder: then it is found again with [`Core::locate`].
    pub async fn clone_again(&self, number: u64, id: RepositoryId, stop: CancellationToken) -> Result<(), Failure> {
        let saved = self.0.saved(id)?;
        // A folder may have been named by the configuration of a stranger's repository. Only one that the user chose is cloned.
        let address = saved.remote.filter(|address| saved.folder_remotes || address.transport() != Transport::Local);
        let address = address.ok_or_else(|| Failure::new(FailureKind::NotFound))?;
        let request = CloneRequest { address: address.clone(), folder: saved.folder, branch: None, submodules: true };
        let (account, folder) = (saved.account.map(|choice| choice.id), request.folder.clone());
        // One that was chosen for it is of another server if the remote was changed later.
        let account = services::account_at(account.as_ref(), std::slice::from_ref(&address), &self.accounts());
        // A worktree that lay elsewhere knows nothing of the new one.
        let _one = self.0.gates(id).opens.lock_owned().await;
        self.clone_into(number, request, account, stop).await?;
        // One that was open when the folder went knows only the old repository.
        let open = lock(&self.0.repos).get(&id).cloned();
        if let Some(repo) = open {
            repo.leave();
        }
        self.0.change_saved(id, |saved| {
            saved.folder = folder;
            (saved.last_worktree, saved.main_worktree, saved.missing) = (None, None, false);
        });
        (self.0.parts.tell)(Event::List);
        Ok(())
    }

    /// Runs what writes to its end, even if whoever asked is gone.
    pub(crate) async fn written<A: Send + 'static>(
        &self,
        work: impl Future<Output = Result<A, Failure>> + Send + 'static,
    ) -> Result<A, Failure> {
        self.0.writes.spawn(work).await.map_err(|error| fell(&error))?
    }

    /// Takes a repository from the list. Its folder stays; moving that to the trash too is [`Core::trash_folder`].
    pub fn remove(&self, id: RepositoryId) {
        if let Some(repo) = lock(&self.0.repos).remove(&id) {
            repo.stop();
        }
        self.0.parts.store.change_state(|state| state.remove_repository(id));
        lock(&self.0.facts).remove(&id);
        lock(&self.0.selections).retain(|(of, _), _| *of != id);
        (self.0.parts.tell)(Event::List);
    }

    /// Moves the folder of a repository to the trash and takes it from the list. What writes in it goes on to its end first.
    ///
    /// # Errors
    /// `NoTrash` if it did not go: it stays in the list then, and open if it was. Should the system delete it instead, that comes as [`Event::Background`].
    pub async fn trash_folder(&self, id: RepositoryId) -> Result<(), Failure> {
        let folder = self.0.saved(id)?.folder;
        let (core, gates) = (self.clone(), self.0.gates(id));
        let work = async move {
            let _opens = gates.opens.lock_owned().await;
            let _writes = gates.writes.take().await;
            // Windows moves no folder that is watched.
            let open = lock(&core.0.repos).get(&id).cloned();
            if let Some(repo) = &open {
                repo.stop_following().await;
            }
            let outcome = (core.0.parts.trash)(vec![folder]).await;
            if let Some(stayed) = outcome.stayed.first() {
                if let Some(repo) = &open {
                    repo.start_following();
                }
                return Err(Failure::with_details(FailureKind::NoTrash, stayed.why.to_string()));
            }
            core.remove(id);
            if !outcome.deleted.is_empty() {
                let text = "The system deleted the folder for good instead of moving it to the trash.";
                (core.0.parts.tell)(Event::Background(None, Failure::with_details(FailureKind::Unknown, text)));
            }
            Ok(())
        };
        self.written(work).await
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
        let root = home_of(found.layout(), folder);
        self.0.change_saved(id, |saved| {
            saved.folder = root;
            saved.last_worktree = None;
            saved.main_worktree = None;
            saved.missing = false;
        });
        (self.0.parts.tell)(Event::List);
        Ok(())
    }

    /// Opens a repository, in the worktree that was chosen last, or in its own folder if that worktree is gone. A [`Repo`] of it that is open already is
    /// left then.
    ///
    /// # Errors
    /// `RepositoryGone`: it is marked as missing then. `OwnedByOther`, `GitMissing`…
    pub async fn open(&self, id: RepositoryId) -> Result<Opening, Failure> {
        let opens = self.0.gates(id).opens;
        let _one = opens.lock().await;
        let (folder, way) = self.0.way_to(id).await?;
        Ok(self.enter(id, folder, way).await)
    }

    /// Goes to another worktree of a repository, and remembers it once it is open. The `Repo` that was open before is left then. After a question of trust
    /// this is what is called again, not [`Core::open`].
    ///
    /// # Errors
    /// As in [`Core::open`]. `RepositoryGone` if this worktree is gone: what was open stays open, and no other is opened in its place.
    pub async fn open_worktree(&self, id: RepositoryId, folder: &Path) -> Result<Opening, Failure> {
        let opens = self.0.gates(id).opens;
        let _one = opens.lock().await;
        let way = self.0.way_into(id, folder).await?;
        Ok(self.enter(id, folder.to_owned(), way).await)
    }

    /// Goes in. If this is dropped in the middle, nothing of it stays behind.
    async fn enter(&self, id: RepositoryId, folder: PathBuf, way: Way) -> Opening {
        let engine = match way {
            Way::Open(engine) => engine,
            Way::Trust(question) => return Opening::Trust(question),
        };
        let repo = Repo::new(Arc::clone(&self.0), id, folder.clone(), engine);
        let mut unfinished = Unfinished(Some(repo.clone()));
        repo.begin().await;
        // Nothing waits from here on.
        unfinished.0 = None;
        self.0.parts.store.change_state(|state| {
            state.open_repository(id, Moment::now());
            if let Some(saved) = state.repository_mut(id) {
                saved.last_worktree = Some(folder);
            }
        });
        let before = lock(&self.0.repos).insert(id, repo.clone());
        if let Some(before) = before {
            before.stop();
        }
        // The app ended meanwhile, or it was taken from the list.
        if self.0.writes.is_closed() || self.0.saved(id).is_err() {
            repo.leave();
        }
        (self.0.parts.tell)(Event::List);
        Opening::Ready(repo)
    }

    /// The user agrees to what a [`TrustQuestion`] listed, and to nothing else. Then what gave the question is called again.
    pub fn trust(&self, question: &TrustQuestion) {
        self.0.change_saved(question.repository, |saved| saved.give_trust(question.hash.clone(), Moment::now()));
    }

    /// The user says that a folder of somebody else on this computer is all right: the one that `OwnedByOther` names, and no other. It is written into their
    /// own configuration of Git, so it counts for other programs too, which the question has to say. Then what failed is done again.
    ///
    /// # Errors
    /// If it can't be written; `Unknown` for what would stand for more than one folder.
    pub async fn trust_owner(&self, folder: &Path) -> Result<(), Failure> {
        let (git, folder) = (self.0.git().await?, folder.to_owned());
        self.written(async move { git.trust_folder(&folder).await }).await
    }

    /// Looks at every repository of the list, one after the other: whether it is there, where it comes from, and what its marks are. Nothing that the
    /// user has not agreed to is started. It may be dropped at any time.
    pub async fn look_at_all(&self) {
        let ids: Vec<_> = self.0.parts.store.state().repositories().iter().map(SavedRepository::id).collect();
        for id in ids {
            if lock(&self.0.repos).contains_key(&id) {
                continue;
            }
            if let Ok((_, Way::Open(engine))) = self.0.way_to(id).await {
                let remote = engine.repository.remotes().await.ok().and_then(|all| {
                    let origin = all.iter().position(|remote| remote.name.to_string() == "origin").unwrap_or(0);
                    all.into_iter().nth(origin)?.fetch
                });
                let marks = if self.0.parts.store.settings().advanced.state_in_list { marks(&engine.repository).await } else { None };
                self.0.keep_remote(id, remote.as_ref());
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
    // What it fell over can name a file or an address.
    tracing::error!(is_panic = error.is_panic(), "what wrote fell over");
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

    /// Remembers where a repository comes from, for the list of the next start.
    pub(crate) fn keep_remote(&self, id: RepositoryId, remote: Option<&RemoteAddress>) {
        if self.saved(id).is_ok_and(|saved| saved.remote.as_ref() != remote) {
            self.change_saved(id, |saved| saved.remote = remote.cloned());
        }
    }

    /// What lets one after the other into a repository.
    pub(crate) fn gates(&self, id: RepositoryId) -> Gates {
        lock(&self.gates).entry(id).or_default().clone()
    }

    /// The worktree that was chosen last and the way into it. If that one is gone, and only then, it is the repository's own folder.
    pub(crate) async fn way_to(&self, id: RepositoryId) -> Result<(PathBuf, Way), Failure> {
        let saved = self.saved(id)?;
        if let Some(folder) = saved.last_worktree.filter(|folder| *folder != saved.folder) {
            match self.way_into(id, &folder).await {
                Err(failure) if matches!(failure.kind, FailureKind::RepositoryGone(_)) => {}
                way => return Ok((folder, way?)),
            }
        }
        let way = self.way_into(id, &saved.folder).await;
        let is_missing = matches!(&way, Err(failure) if matches!(failure.kind, FailureKind::RepositoryGone(_)));
        if is_missing != saved.missing {
            self.change_saved(id, |saved| saved.missing = is_missing);
            (self.parts.tell)(Event::List);
        }
        Ok((saved.folder, way?))
    }

    /// The way into exactly this folder, and whether the user agreed to what the repository would start there.
    pub(crate) async fn way_into(&self, id: RepositoryId, folder: &Path) -> Result<Way, Failure> {
        let saved = self.saved(id)?;
        let git = self.git().await?;
        let found = Found::look(&git, folder).await?;
        // Git goes upwards: for a worktree that is gone it finds the repository around it.
        if !begins_in(folder.to_owned(), found.layout().clone()).await? {
            return Err(Failure::new(FailureKind::RepositoryGone(folder.to_owned())));
        }
        // Another repository can stand where a worktree of this one was.
        if folder != saved.folder && !has_same_home(&git, &saved.folder, found.layout()).await? {
            return Err(Failure::new(FailureKind::RepositoryGone(folder.to_owned())));
        }
        let programs = found.programs().await?;
        if !programs.is_empty() && !saved.trusts(programs.hash()) {
            let (folder, hash) = (folder.to_owned(), programs.hash().to_owned());
            return Ok(Way::Trust(TrustQuestion { repository: id, folder, programs: programs.list().to_vec(), hash }));
        }
        let loosens = loosens(&programs);
        let mark = match found.layout().root.as_ref().map(|root| root.join(".git")) {
            Some(mark) => tokio::fs::symlink_metadata(&mark).await.is_ok().then_some(mark),
            None => None,
        };
        let repository = found.open(&programs, Some(programs.hash()))?;
        Ok(Way::Open(Engine { repository, mark, loosens }))
    }
}

/// The folder under which a repository that was found in `chosen` stands in the list. If its files lie somewhere else, Git would not find it from there.
fn home_of(layout: &Layout, chosen: &Path) -> PathBuf {
    layout.root.clone().filter(|_| !layout.elsewhere).unwrap_or_else(|| chosen.to_owned())
}

/// Whether what was found belongs to the repository in this folder: all worktrees of one share a folder. If nothing is there to compare with, nobody can say so.
async fn has_same_home(git: &Git, folder: &Path, layout: &Layout) -> Result<bool, Failure> {
    let home = match Found::look(git, folder).await {
        Ok(found) => found.layout().common_dir.clone(),
        Err(failure) if matches!(failure.kind, FailureKind::RepositoryGone(_)) => return Ok(false),
        Err(failure) => return Err(failure),
    };
    let here = layout.common_dir.clone();
    let look = tokio::task::spawn_blocking(move || {
        home == here || home.canonicalize().is_ok_and(|home| here.canonicalize().is_ok_and(|here| home == here))
    });
    look.await.map_err(|error| fell(&error))
}

/// Whether the repository that was found begins in this folder, and not in one above it.
async fn begins_in(folder: PathBuf, layout: Layout) -> Result<bool, Failure> {
    let look = tokio::task::spawn_blocking(move || {
        let is_here =
            |path: &Path| path == folder || path.canonicalize().is_ok_and(|path| folder.canonicalize().is_ok_and(|folder| path == folder));
        // A bare one is its own folder. One whose files lie somewhere else, which the user is asked about, begins where its `.git` is.
        is_here(&layout.git_dir)
            || layout.root.as_deref().is_some_and(is_here)
            || ((layout.elsewhere || layout.bare) && folder.join(".git").symlink_metadata().is_ok())
    });
    look.await.map_err(|error| fell(&error))
}

#[cfg(test)]
mod tests {
    use asya_for_git_git::ObjectFormat;

    use super::*;

    fn layout(root: Option<&Path>, git_dir: &Path, elsewhere: bool) -> Layout {
        Layout {
            root: root.map(Path::to_owned),
            git_dir: git_dir.to_owned(),
            common_dir: git_dir.to_owned(),
            bare: root.is_none(),
            linked: false,
            elsewhere,
            objects: ObjectFormat::Sha1,
            shallow: false,
            sparse: false,
            partial: false,
        }
    }

    /// A folder that goes while something writes in it would be in the trash with half of that.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_folder_goes_to_the_trash_after_what_writes_in_it() {
        let yard = crate::common::yard();
        let root = yard.boat("lamp", &[]);
        let id = yard.open(&root).await.id();
        let writing = yard.core.0.gates(id).writes.take().await;
        let mut going = std::pin::pin!(yard.core.trash_folder(id));
        assert!(timeout(Duration::from_millis(50), &mut going).await.is_err());
        assert!(root.exists());
        drop(writing);
        assert_eq!(going.await, Ok(()));
        assert!(!root.exists() && yard.core.repositories("").is_empty());
    }

    /// Whenever it is given up, no watch and no question goes on.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_opening_that_was_given_up_leaves_nothing() {
        let yard = crate::common::yard();
        let id = yard.core.add(&yard.boat("lamp", &[])).await.unwrap();
        let before = Arc::strong_count(&yard.core.0);
        for wait in [0, 5, 20, 40, 80, 160] {
            if let Ok(opening) = timeout(Duration::from_millis(wait), yard.core.open(id)).await {
                let Ok(Opening::Ready(repo)) = opening else { panic!("it starts nothing") };
                repo.leave();
            }
        }
        let ends = async {
            while Arc::strong_count(&yard.core.0) > before {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        assert!(timeout(Duration::from_secs(20), ends).await.is_ok());
    }

    #[tokio::test]
    async fn a_repository_around_a_folder_is_not_the_one_in_it() {
        let boats = tempfile::tempdir().unwrap();
        let (main, tree) = (boats.path().join("lamp"), boats.path().join("lamp/trees/oar"));
        std::fs::create_dir_all(&tree).unwrap();
        std::fs::create_dir(main.join(".git")).unwrap();
        let found = || layout(Some(&main), &main.join(".git"), false);
        assert_eq!(begins_in(main.clone(), found()).await, Ok(true));
        assert_eq!(begins_in(tree.clone(), found()).await, Ok(false));
        // Bare ones, and one whose files lie somewhere else.
        assert_eq!(begins_in(main.clone(), layout(None, &main, false)).await, Ok(true));
        assert_eq!(begins_in(main.clone(), layout(None, &main.join(".git"), false)).await, Ok(true));
        assert_eq!(begins_in(main.clone(), layout(Some(&tree), &main.join(".git"), true)).await, Ok(true));
        assert_eq!(begins_in(tree.clone(), layout(None, &main, false)).await, Ok(false));
        assert_eq!(home_of(&layout(Some(&tree), &main.join(".git"), true), &main), main);
        assert_eq!(home_of(&found(), &tree), main);
    }
}
