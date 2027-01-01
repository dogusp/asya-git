//! One open repository: what is known of it, the worker that changes it, and the watch that keeps it fresh. What it is asked stands in `reading.rs`,
//! what it does in `doing.rs`.

use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use asya_for_git_git::{Compared, Control, DiffOptions, ReadDiff, Repository, Takes, Wanted};
use asya_for_git_helper::Ssh;
use asya_for_git_model::{AccountId, Failure, FailureKind, Progress, Remote, RemoteName, RepoPath, RepositoryId, Revision, Status};
use asya_for_git_store::Moment;
use asya_for_git_watch::{self as watch, Changes as Kinds, Event as Seen, Hold, Options, Watch};
use tokio::{
    sync::mpsc,
    time::{Instant, sleep},
};
use tokio_util::sync::CancellationToken;

use crate::{
    Command, Event, Outcome, Part, RemoteButton,
    app::{Engine, Inner, PROGRESS, Way, fell},
    list::{Facts, Marks},
    lock, questions,
    selection::Selection,
    services::{self, At},
};

/// So many changed files are listed.
const MOST_FILES: usize = 100_000;

/// An open repository, in one of its worktrees. Copies are cheap and are the same one.
///
/// What it is asked can be dropped at any time. An answer is never older than the last change of ours: a question that was on its way when a command ended
/// is asked again. After [`Repo::leave`] every question fails with `Cancelled`.
#[derive(Clone)]
pub struct Repo(pub(crate) Arc<Shared>);

pub(crate) struct Shared {
    pub(crate) core: Arc<Inner>,
    pub(crate) id: RepositoryId,
    engine: Mutex<Engine>,
    /// Whoever holds it writes.
    turn: tokio::sync::Mutex<()>,
    /// How many commands have ended.
    ended: AtomicU64,
    /// Numbers of the looks at the status.
    looks: AtomicU64,
    left: CancellationToken,
    /// The user sees the window.
    pub(crate) is_seen: AtomicBool,
    pub(crate) now: Mutex<Now>,
    watch: OnceLock<Watch>,
    ssh: tokio::sync::OnceCell<Ssh>,
    /// What the service calls this repository, and for which address and account that was asked.
    pub(crate) at: Mutex<Option<At>>,
}

/// What is known at the moment.
#[derive(Default)]
pub(crate) struct Now {
    /// The look it comes from.
    look: u64,
    pub(crate) status: Option<Arc<Status>>,
    pub(crate) selection: Arc<Selection>,
    pub(crate) remotes: Vec<Remote>,
    /// The diff of the working tree that is shown, for discarding lines of it.
    pub(crate) shown: Option<Arc<ReadDiff>>,
    is_rewritten: bool,
    running: Option<Running>,
}

/// What writes at the moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Running {
    /// What it does: [`Command::words`].
    pub words: String,
    /// How far it is, if git says so.
    pub progress: Option<Progress>,
}

impl Repo {
    pub(crate) async fn begin(core: Arc<Inner>, id: RepositoryId, engine: Engine) -> Self {
        let repo = Self(Arc::new(Shared {
            core,
            id,
            engine: Mutex::new(engine),
            turn: tokio::sync::Mutex::default(),
            ended: AtomicU64::default(),
            looks: AtomicU64::default(),
            left: CancellationToken::new(),
            is_seen: AtomicBool::new(true),
            now: Mutex::default(),
            watch: OnceLock::new(),
            ssh: tokio::sync::OnceCell::new(),
            at: Mutex::default(),
        }));
        repo.beside(|repo| async move { repo.follow().await });
        // What the window shows first. A failure comes again with the first question of the interface.
        if let Err(failure) = repo.refresh().await {
            tracing::warn!(kind = kind_name(&failure), "the repository could not be read");
        }
        // Both go by the remotes, which are known now.
        repo.beside(|repo| async move { repo.fetch_now_and_then().await });
        repo.beside(|repo| async move { repo.ask_now_and_then().await });
        repo
    }

    /// Goes on beside everything else until the repository is left. Dropped in the middle it only stops watching and asking.
    fn beside<F: Future<Output = ()> + Send + 'static>(&self, work: impl FnOnce(Self) -> F) {
        let (left, work) = (self.0.left.clone(), work(self.clone()));
        tokio::spawn(async move {
            tokio::select! {
                () = left.cancelled() => {}
                () = work => {}
            }
        });
    }

    /// Its number in the list.
    #[must_use]
    pub fn id(&self) -> RepositoryId {
        self.0.id
    }

    /// The folder with the files that is open now: the repository's own or that of another worktree.
    #[must_use]
    pub fn folder(&self) -> PathBuf {
        let repository = self.engine().repository;
        repository.layout().root.clone().unwrap_or_else(|| repository.layout().git_dir.clone())
    }

    /// Leaves it: another one is opened, or none. Questions end and nothing is watched any more; what writes goes on to its end.
    pub fn leave(&self) {
        self.stop();
        let mut repos = lock(&self.0.core.repos);
        if repos.get(&self.0.id).is_some_and(|known| Arc::ptr_eq(&known.0, &self.0)) {
            repos.remove(&self.0.id);
        }
    }

    pub(crate) fn stop(&self) {
        self.0.left.cancel();
    }

    /// Whether the user sees the window. While not, nothing is looked at now and then.
    pub fn set_seen(&self, is_seen: bool) {
        self.0.is_seen.store(is_seen, Ordering::Release);
        if let Some(watch) = self.0.watch.get() {
            watch.set_seen(is_seen);
        }
    }

    pub(crate) fn engine(&self) -> Engine {
        lock(&self.0.engine).clone()
    }

    pub(crate) fn tell(&self, event: Event) {
        (self.0.core.parts.tell)(event);
    }

    fn changed(&self, part: Part) {
        self.tell(Event::Changed(self.0.id, part));
    }

    /// Asks the repository. What began before a command ended is asked again.
    pub(crate) async fn read<T, F>(&self, ask: impl Fn(Repository) -> F) -> Result<T, Failure>
    where
        F: Future<Output = Result<T, Failure>>,
    {
        let mut was_opened_again = false;
        loop {
            let before = self.0.ended.load(Ordering::Acquire);
            let answer = tokio::select! {
                biased;
                () = self.0.left.cancelled() => return Err(Failure::new(FailureKind::Cancelled)),
                answer = ask(self.engine().repository) => answer,
            };
            if self.0.ended.load(Ordering::Acquire) != before {
                continue;
            }
            match &answer {
                Err(failure) if failure.kind == FailureKind::NotTrusted && !was_opened_again => {
                    self.open_again().await?;
                    was_opened_again = true;
                }
                _ => return answer,
            }
        }
    }

    /// Something of its configuration or its hooks is new. It goes on by itself if the user agreed to exactly that before.
    async fn open_again(&self) -> Result<(), Failure> {
        match self.0.core.way_to(self.0.id).await? {
            Way::Open(engine) => {
                *lock(&self.0.engine) = engine;
                Ok(())
            }
            Way::Trust(_) => {
                self.tell(Event::TrustNeeded(self.0.id));
                Err(Failure::new(FailureKind::NotTrusted))
            }
        }
    }

    /// Looks at the repository anew. The watch does it by itself; this is for the user's own "look again" and for a window that comes to the front.
    ///
    /// # Errors
    /// What `git` says.
    pub async fn refresh(&self) -> Result<(), Failure> {
        let look = self.0.looks.fetch_add(1, Ordering::AcqRel) + 1;
        let status = self.read(|repository| async move { repository.status(MOST_FILES).await }).await?.status;
        let remotes = self.read(|repository| async move { repository.remotes().await }).await?;
        let is_rewritten = self.is_rewritten(&status).await;
        let new_diffs = self.lines_that_moved(&status).await;
        let marks = Marks {
            has_changes: !status.is_clean(),
            ahead: status.upstream.as_ref().map_or(0, |upstream| upstream.ahead),
            behind: status.upstream.as_ref().map_or(0, |upstream| upstream.behind),
        };
        let remote = the_remote(&remotes, &status).and_then(|name| remotes.iter().find(|remote| remote.name == name)?.fetch.clone());
        let parts = {
            let mut now = lock(&self.0.now);
            // A later look was quicker.
            if now.look > look {
                return Ok(());
            }
            now.look = look;
            let mut selection = (*now.selection).clone();
            selection.follow(&status);
            for (path, diff) in &new_diffs {
                selection.follow_diff(path, diff.as_ref());
            }
            let has_new_remotes = now.remotes != remotes;
            let is_other =
                has_new_remotes || !new_diffs.is_empty() || now.is_rewritten != is_rewritten || now.status.as_deref() != Some(&status);
            now.selection = Arc::new(selection);
            now.status = Some(Arc::new(status));
            now.remotes = remotes;
            now.is_rewritten = is_rewritten;
            (is_other, has_new_remotes)
        };
        let before = lock(&self.0.core.facts).insert(self.0.id, Facts { remote: remote.clone(), marks: Some(marks) });
        if before.is_none_or(|before| before.marks != Some(marks) || before.remote != remote) {
            self.tell(Event::List);
        }
        if parts.1 {
            self.changed(Part::Settings);
        }
        if parts.0 {
            self.changed(Part::Status);
        }
        Ok(())
    }

    /// The files of which lines are chosen and that are not as they were, with their new diff.
    async fn lines_that_moved(&self, status: &Status) -> Vec<(RepoPath, Option<Arc<ReadDiff>>)> {
        let diffs = lock(&self.0.now).selection.by_lines();
        let mut moved = Vec::new();
        for diff in diffs {
            let seen = &diff;
            if !matches!(self.read(|repository| async move { repository.is_as_seen(seen).await }).await, Ok(false)) {
                continue;
            }
            let path = &diff.file().path;
            // One that is no change any more is forgotten with the status.
            let Some(wanted) = status.changes.iter().find(|change| change.path == *path).map(Wanted::from) else { continue };
            let (wanted, options) = (&wanted, DiffOptions::default());
            let new = self
                .read(|repository| async move { repository.diff(&Compared::WorkingTree, wanted, &options).await })
                .await
                .ok()
                .and_then(|mut all| (all.len() == 1).then(|| Arc::new(all.remove(0))));
            moved.push((path.clone(), new));
        }
        moved
    }

    /// Whether everything that is only at the remote was here before a rewrite of ours, so that nobody else's work is there. The records of what can be
    /// taken back say it, so it is known after a restart too.
    async fn is_rewritten(&self, status: &Status) -> bool {
        let Some(upstream) = status.upstream.as_ref().filter(|upstream| upstream.exists && upstream.ahead > 0 && upstream.behind > 0)
        else {
            return false;
        };
        let Ok(undos) = self.read(|repository| async move { repository.undos().await }).await else { return false };
        let there = Revision::Ref(upstream.branch.to_ref_at(&upstream.remote));
        let rewrote = [Takes::Amend, Takes::Rebase, Takes::Rewrite, Takes::Reset, Takes::Undo];
        for undo in undos.iter().filter(|undo| rewrote.contains(&undo.takes) && undo.branch().as_ref() == status.head.branch()) {
            let Some(before) = undo.before.clone().map(Revision::Object) else { continue };
            let (before, there) = (&before, &there);
            if let Ok((_, 0)) = self.read(|repository| async move { repository.ahead_behind(before, there).await }).await {
                return true;
            }
        }
        false
    }

    /// The button for the remote. None until the repository was read.
    #[must_use]
    pub fn remote_button(&self) -> Option<RemoteButton> {
        let now = lock(&self.0.now);
        let status = now.status.as_ref()?;
        let remote = the_remote(&now.remotes, status);
        Some(RemoteButton::new(status, remote.as_ref(), now.is_rewritten))
    }

    /// When its remotes were last asked.
    #[must_use]
    pub fn fetched(&self) -> Option<Moment> {
        self.0.core.parts.store.state().repository(self.0.id)?.fetched
    }

    /// What writes now, for the toolbar.
    #[must_use]
    pub fn running(&self) -> Option<Running> {
        lock(&self.0.now).running.clone()
    }

    /// The remote that the button, new branches and the service go by.
    pub(crate) fn remote(&self) -> Option<Remote> {
        let now = lock(&self.0.now);
        let name = the_remote(&now.remotes, now.status.as_ref()?)?;
        now.remotes.iter().find(|remote| remote.name == name).cloned()
    }

    /// Does something, after all that was asked for before. It goes on to its end even if this is dropped; it is stopped with `stop` and then ends in an
    /// orderly way. Until then other questions are answered as ever.
    ///
    /// # Errors
    /// What went wrong; its ways out are in [`Failure::ways_out`]. `Cancelled` if it was stopped.
    pub async fn run(&self, command: Command, stop: CancellationToken) -> Result<Outcome, Failure> {
        self.run_for(command, stop, true).await
    }

    /// `asks`: the user may be asked something, as they wait for it. What runs in the background shows no dialog.
    async fn run_for(&self, command: Command, stop: CancellationToken, asks: bool) -> Result<Outcome, Failure> {
        let repo = self.clone();
        let work = async move {
            let _turn = tokio::select! {
                biased;
                () = stop.cancelled() => return Err(Failure::new(FailureKind::Cancelled)),
                turn = repo.0.turn.lock() => turn,
            };
            repo.work(&command, stop, asks).await
        };
        self.0.core.writes.spawn(work).await.map_err(|error| fell(&error))?
    }

    async fn work(&self, command: &Command, stop: CancellationToken, asks: bool) -> Result<Outcome, Failure> {
        // This also looks whether there is something new that nobody agreed to. Later than here nothing is done twice.
        let remotes = match self.engine().repository.remotes().await {
            Err(failure) if failure.kind == FailureKind::NotTrusted => {
                self.open_again().await?;
                self.engine().repository.remotes().await?
            }
            remotes => remotes?,
        };
        let engine = self.engine();
        // The sign-in only where a remote may be reached; a passphrase may be asked for to sign, too.
        let account = if command.may_reach_a_remote() && !engine.loosens { self.account_of(&remotes) } else { None };
        let addresses = remotes.iter().flat_map(|remote| [remote.fetch.clone(), remote.push.clone()]).flatten().collect();
        let ssh =
            *self.0.ssh.get_or_init(|| async { engine.repository.ssh_version().await.map_or(Ssh::Missing, |text| Ssh::read(&text)) }).await;
        let git = self.0.core.git().await?;
        let attended = questions::attend(&self.0.core, &git, Some(self.0.id), account, addresses, ssh, asks)?;
        let (sender, mut progress) = mpsc::unbounded_channel();
        let control = Control {
            cancel: stop,
            progress: Some(sender),
            asking: attended.as_ref().map(|attended| attended.asking.clone()),
            folders: lock(&self.0.core.folders).contains(&self.0.id),
        };
        let held = self.0.watch.get().map(Watch::hold);
        let begun = Begun::new(self, command.words(), held);
        let answer = {
            let mut work = std::pin::pin!(self.perform(command, &engine.repository, &control));
            let mut told: Option<Instant> = None;
            loop {
                tokio::select! {
                    answer = &mut work => break answer,
                    Some(progress) = progress.recv() => {
                        if let Some(running) = &mut lock(&self.0.now).running {
                            running.progress = Some(progress);
                        }
                        if told.is_none_or(|told| told.elapsed() >= PROGRESS) {
                            told = Some(Instant::now());
                            self.tell(Event::Running(self.0.id));
                        }
                    }
                }
            }
        };
        drop(attended);
        drop(begun);
        // The answer is about a repository that the window can show. What fails here comes again with the next question.
        if let Err(failure) = self.refresh().await {
            tracing::debug!(kind = kind_name(&failure), "not read after a command");
        }
        self.changed(Part::Refs);
        if let Err(failure) = &answer {
            tracing::info!(kind = kind_name(failure), "a command failed");
        }
        answer
    }

    /// The account whose sign-in belongs to these remotes.
    pub(crate) fn account_of(&self, remotes: &[Remote]) -> Option<AccountId> {
        let state = self.0.core.parts.store.state();
        let chosen = state.repository(self.0.id).and_then(|saved| saved.account.as_ref()).map(|choice| choice.id.clone());
        let accounts: Vec<_> = state.accounts().iter().map(|saved| saved.account.clone()).collect();
        let addresses: Vec<_> = remotes.iter().filter_map(|remote| remote.fetch.clone()).collect();
        services::account_for(chosen.as_ref(), &addresses, &accounts)
    }

    /// Keeps what is known fresh until the folder is gone. Where the system does not tell of changes, it is looked now and then.
    async fn follow(&self) {
        let layout = self.engine().repository.layout().clone();
        let layout = watch::Layout { worktree: layout.root, git_dir: layout.git_dir, common_dir: layout.common_dir };
        // The engine can't say yet what is ignored, so everything is watched, up to the limit of `watch`.
        let started = watch::start(layout, Arc::new(|_, _| false), Options::default()).await;
        let (watch, mut events) = match started {
            Ok(started) => started,
            Err(error) => {
                tracing::warn!(%error, "the repository is not watched");
                return;
            }
        };
        let _ = self.0.watch.set(watch);
        while let Some(event) = events.next().await {
            let kinds = match event {
                Seen::Changed(kinds) => kinds,
                Seen::Poll => Kinds::ALL,
                Seen::Reach(reach) => {
                    tracing::debug!(?reach, "how much is watched");
                    continue;
                }
                Seen::Gone => {
                    self.0.core.change_saved(self.0.id, |saved| saved.missing = true);
                    self.tell(Event::Gone(self.0.id));
                    self.tell(Event::List);
                    return;
                }
            };
            self.engine().repository.changed_outside();
            match self.refresh().await {
                Ok(()) => {}
                // It was told, or ends.
                Err(failure) if matches!(failure.kind, FailureKind::NotTrusted | FailureKind::Cancelled) => {}
                Err(failure) => self.tell(Event::Background(Some(self.0.id), failure)),
            }
            if [Kinds::REFS, Kinds::HEAD, Kinds::WORKTREES].into_iter().any(|kind| kinds.contains(kind)) {
                self.changed(Part::Refs);
            }
        }
    }

    /// Fetches once an hour or so, as GitHub Desktop does, if the setting allows it. It tells nothing but what is new.
    async fn fetch_now_and_then(&self) {
        const EVERY: Duration = Duration::from_secs(60 * 60);
        const LOOK: Duration = Duration::from_secs(5 * 60);
        loop {
            sleep(Duration::from_secs(30)).await;
            let age = self.fetched().and_then(|moment| moment.time().elapsed().ok());
            let is_due = age.is_none_or(|age| age >= EVERY);
            let is_wanted = self.0.core.parts.store.settings().advanced.background_fetch;
            let Some(remote) = self.remote().filter(|_| is_due && is_wanted) else {
                sleep(LOOK).await;
                continue;
            };
            // Nobody waits for it, so it stops when the repository is left or the app ends.
            match self.run_for(Command::Fetch(Some(remote.name)), self.0.left.child_token(), false).await {
                // Offline is said by the toolbar alone, and a missing sign-in by the event of its own.
                Ok(_) => {}
                Err(failure) => tracing::info!(kind = kind_name(&failure), "not fetched in the background"),
            }
            sleep(LOOK).await;
        }
    }
}

/// While this is there, something writes. At its end, whatever ended it, questions that were on their way are asked again.
struct Begun<'a> {
    repo: &'a Repo,
    _held: Option<Hold>,
}

impl<'a> Begun<'a> {
    fn new(repo: &'a Repo, words: String, held: Option<Hold>) -> Self {
        lock(&repo.0.now).running = Some(Running { words, progress: None });
        repo.tell(Event::Running(repo.0.id));
        Self { repo, _held: held }
    }
}

impl Drop for Begun<'_> {
    fn drop(&mut self) {
        self.repo.0.ended.fetch_add(1, Ordering::AcqRel);
        lock(&self.repo.0.now).running = None;
        self.repo.tell(Event::Running(self.repo.0.id));
    }
}

/// The kind without what is in it: names and paths stay out of the log.
pub(crate) fn kind_name(failure: &Failure) -> String {
    let whole = format!("{:?}", failure.kind);
    whole.split(['(', ' ']).next().unwrap_or_default().to_owned()
}

/// The remote a repository goes by: that of the branch, else `origin`, else the first.
fn the_remote(remotes: &[Remote], status: &Status) -> Option<RemoteName> {
    let has = |name: &RemoteName| remotes.iter().any(|remote| remote.name == *name);
    let of_branch = status.upstream.as_ref().map(|upstream| upstream.remote.clone()).filter(has);
    of_branch.or_else(|| Some(RemoteName::origin()).filter(has)).or_else(|| Some(remotes.first()?.name.clone()))
}

#[cfg(test)]
mod tests {
    use asya_for_git_model::{BranchName, Head, Upstream};

    use super::*;

    #[test]
    fn the_branchs_own_remote_comes_first() {
        let remote = |name: &str| Remote { name: RemoteName::new(name).unwrap(), fetch: None, push: None };
        let mut status = Status {
            head: Head::Unborn(BranchName::new("main").unwrap()),
            upstream: None,
            changes: Vec::new(),
            cut_off: None,
            operation: None,
        };
        let name = |remotes: &[Remote], status: &Status| the_remote(remotes, status).map(|name| name.to_string());
        assert_eq!(name(&[], &status), None);
        assert_eq!(name(&[remote("a"), remote("b")], &status).as_deref(), Some("a"));
        assert_eq!(name(&[remote("a"), remote("origin")], &status).as_deref(), Some("origin"));
        let branch = BranchName::new("main").unwrap();
        status.upstream = Some(Upstream { remote: RemoteName::new("a").unwrap(), branch, exists: true, ahead: 0, behind: 0 });
        assert_eq!(name(&[remote("origin"), remote("a")], &status).as_deref(), Some("a"));
        assert_eq!(name(&[remote("origin")], &status).as_deref(), Some("origin"), "a remote that is gone counts for nothing");
    }

    /// It was on its way when a command ended, so what it says may be from before.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_question_from_before_a_command_ended_is_asked_again() {
        let yard = crate::common::yard();
        let root = yard.boat("lamp", &[]);
        let repo = &yard.open(&root).await;
        let times = &AtomicU64::new(0);
        let answer = repo
            .read(|repository| async move {
                let tags = repository.refs().await?.tags.len();
                if times.fetch_add(1, Ordering::SeqCst) == 0 {
                    let at = repo.status().and_then(|status| status.head.commit().cloned()).unwrap();
                    let name = asya_for_git_model::TagName::new("v1").unwrap();
                    crate::common::done(repo, Command::CreateTag { name, at, message: None }).await;
                }
                Ok(tags)
            })
            .await;
        assert_eq!((answer, times.load(Ordering::SeqCst)), (Ok(1), 2));
    }

    #[test]
    fn the_log_gets_no_names() {
        let failure = Failure::new(FailureKind::WouldOverwrite(vec![RepoPath::new("secret/plan.md").unwrap()]));
        assert_eq!(kind_name(&failure), "WouldOverwrite");
        assert_eq!(kind_name(&Failure::new(FailureKind::Offline)), "Offline");
    }
}
