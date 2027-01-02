//! One open repository: what is known of it, the worker that changes it, and the watch that keeps it fresh. What it is asked stands in `reading.rs`,
//! what it does in `doing.rs`.

use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use asya_for_git_git::{Compared, Control, DiffOptions, Git, ReadDiff, Repository, Takes, Wanted};
use asya_for_git_helper::Ssh;
use asya_for_git_model::{
    Account, AccountId, Failure, FailureKind, Progress, Remote, RemoteAddress, RemoteName, RepoPath, RepositoryId, Revision, Status,
};
use asya_for_git_store::Moment;
use asya_for_git_watch::{Hold, Watch};
use tokio::{
    sync::mpsc,
    task::JoinHandle,
    time::{Instant, interval, sleep_until},
};
use tokio_util::sync::CancellationToken;

use crate::{
    Ask, Command, Event, Outcome, Part, RemoteButton,
    app::{Engine, Inner, PROGRESS, Way, fell},
    branches::Branches,
    doing::Taken,
    list::{Facts, Marks},
    lock,
    possible::{Possible, Seen},
    questions,
    reaching::{Line, addresses_of},
    reruns::Reruns,
    rules::Known,
    said::Said,
    selection::Selection,
    services::{self, At},
    turns::{Turn, Turns},
};

/// So many changed files are listed.
const MOST_FILES: usize = 100_000;
/// So many commits that are only at the remote are looked at, whether they are the user's own.
const OWN_LOOKED_AT: usize = 1000;
/// So many lines of a hook wait to be taken over. More are left out.
const HEARD: usize = 256;
/// How often it is looked whether what runs at the host of a Flatpak still answers.
const SILENCE: Duration = Duration::from_secs(1);

/// An open repository, in one of its worktrees. Copies are cheap and are the same one.
///
/// What it is asked can be dropped at any time. An answer is never older than the last change of ours: a question that was on its way when a command ended
/// is asked again. After [`Repo::leave`] every question fails with `Cancelled`.
#[derive(Clone)]
pub struct Repo(pub(crate) Arc<Shared>);

pub(crate) struct Shared {
    pub(crate) core: Arc<Inner>,
    pub(crate) id: RepositoryId,
    /// The folder that was opened: the repository's own or that of a worktree. It never becomes another one.
    pub(crate) entry: PathBuf,
    engine: Mutex<Engine>,
    /// Whoever has the turn writes.
    pub(crate) turns: Turns,
    /// How many commands have ended.
    ended: AtomicU64,
    /// Numbers of the looks at the status.
    looks: AtomicU64,
    left: CancellationToken,
    /// The user sees the window.
    pub(crate) is_seen: AtomicBool,
    /// The service is to be asked before its time.
    pub(crate) wanted: tokio::sync::Notify,
    pub(crate) now: Mutex<Now>,
    watch: Mutex<Option<Watch>>,
    /// What follows the watch, and how it is stopped.
    following: Mutex<Option<(CancellationToken, JoinHandle<()>)>>,
    ssh: tokio::sync::OnceCell<Ssh>,
    /// What the service calls this repository, and for which address and account that was asked.
    pub(crate) at: Mutex<Option<At>>,
    /// The rules of its branch that the service told last.
    pub(crate) rules: Mutex<Known>,
    /// Whoever asks the service for them.
    pub(crate) asking_rules: tokio::sync::Mutex<()>,
    /// Checks that were started again.
    pub(crate) reruns: Mutex<Reruns>,
}

/// What is known at the moment.
#[derive(Default)]
pub(crate) struct Now {
    /// The look it comes from.
    look: u64,
    pub(crate) status: Option<Arc<Status>>,
    pub(crate) selection: Arc<Selection>,
    pub(crate) remotes: Vec<Remote>,
    is_rewritten: bool,
    running: Option<Running>,
    /// The number of the command that this is, and that of the last one the user gave.
    running_of: u64,
    last_number: u64,
    /// What the user asked for and what has not ended, the first one first, with the words for each. The one that runs is among them.
    asked_for: BTreeMap<u64, String>,
    /// What the hooks of the last command said that the user gave.
    said: Said,
    /// The look the branches come from, and they.
    branches_look: u64,
    pub(crate) branches: Option<Branches>,
    /// Runs of git at the host of a Flatpak that do not answer.
    unanswered: usize,
}

/// What the user asked for that writes at the moment, or that waits only for something in the background to end. What runs in the background by itself is never
/// told, as it keeps nobody from anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Running {
    /// What it does: [`Command::words`].
    pub words: String,
    /// How far it is, if git says so.
    pub progress: Option<Progress>,
}

impl Repo {
    pub(crate) fn new(core: Arc<Inner>, id: RepositoryId, entry: PathBuf, engine: Engine) -> Self {
        let selection = lock(&core.selections).get(&(id, entry.clone())).cloned().unwrap_or_default();
        Self(Arc::new(Shared {
            turns: core.gates(id).writes,
            core,
            id,
            entry,
            engine: Mutex::new(engine),
            ended: AtomicU64::default(),
            looks: AtomicU64::default(),
            left: CancellationToken::new(),
            is_seen: AtomicBool::new(true),
            wanted: tokio::sync::Notify::new(),
            now: Mutex::new(Now { selection, ..Now::default() }),
            watch: Mutex::default(),
            following: Mutex::default(),
            ssh: tokio::sync::OnceCell::new(),
            at: Mutex::default(),
            rules: Mutex::default(),
            asking_rules: tokio::sync::Mutex::default(),
            reruns: Mutex::default(),
        }))
    }

    /// Reads what the window shows first, and keeps it fresh from then on. Whoever drops this in the middle has to [`stop`](Self::stop) it.
    pub(crate) async fn begin(&self) {
        self.start_following();
        // A failure comes again with the first question of the interface.
        if let Err(failure) = self.refresh().await {
            tracing::warn!(kind = kind_name(&failure), "the repository could not be read");
        }
        self.beside(|repo| async move { repo.look_at_branches().await });
        // Both go by the remotes, which are known now.
        self.beside(|repo| async move { repo.fetch_now_and_then().await });
        self.beside(|repo| async move { repo.ask_now_and_then().await });
    }

    pub(crate) fn start_following(&self) {
        let stop = self.0.left.child_token();
        let (repo, ends) = (self.clone(), stop.clone());
        let task = tokio::spawn(async move {
            tokio::select! {
                () = ends.cancelled() => {}
                () = repo.follow() => {}
            }
        });
        *lock(&self.0.following) = Some((stop, task));
    }

    /// Lets go of its folders, so that they can be moved.
    pub(crate) async fn stop_following(&self) {
        let following = lock(&self.0.following).take();
        if let Some((stop, task)) = following {
            stop.cancel();
            let _ = task.await;
        }
        *lock(&self.0.watch) = None;
    }

    /// What is chosen is still so when the repository is opened again.
    pub(crate) fn remember_selection(&self, now: &Now) {
        if !self.0.left.is_cancelled() {
            lock(&self.0.core.selections).insert((self.0.id, self.0.entry.clone()), Arc::clone(&now.selection));
        }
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

    /// The user agreed to a remote that is a folder of this computer ([`FailureKind::FolderNotChosen`](asya_for_git_model::FailureKind::FolderNotChosen)).
    /// It is remembered until the repository has no such remote any more.
    pub fn use_folder(&self) {
        self.0.core.change_saved(self.0.id, |saved| saved.folder_remotes = true);
    }

    pub(crate) fn stop(&self) {
        self.0.left.cancel();
    }

    /// Whether the user sees the window. While not, nothing is looked at now and then.
    pub fn set_seen(&self, is_seen: bool) {
        self.0.is_seen.store(is_seen, Ordering::Release);
        if let Some(watch) = &*lock(&self.0.watch) {
            watch.set_seen(is_seen);
        }
    }

    pub(crate) fn is_seen(&self) -> bool {
        self.0.is_seen.load(Ordering::Acquire)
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
            let engine = self.engine();
            let asked = async {
                engine.is_there().await?;
                ask(engine.repository.clone()).await
            };
            let answer = tokio::select! {
                biased;
                () = self.0.left.cancelled() => return Err(Failure::new(FailureKind::Cancelled)),
                answer = asked => answer,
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

    /// Like [`read`](Self::read), for what leaves something behind: it is not done again because a command ended meanwhile.
    pub(crate) async fn once<T, F>(&self, ask: impl Fn(Repository) -> F) -> Result<T, Failure>
    where
        F: Future<Output = Result<T, Failure>>,
    {
        let asked = || async {
            let engine = self.engine();
            engine.is_there().await?;
            ask(engine.repository.clone()).await
        };
        let done = async {
            match asked().await {
                // That is said before git starts, so nothing was done yet.
                Err(failure) if failure.kind == FailureKind::NotTrusted => {
                    self.open_again().await?;
                    asked().await
                }
                answer => answer,
            }
        };
        tokio::select! {
            biased;
            () = self.0.left.cancelled() => Err(Failure::new(FailureKind::Cancelled)),
            answer = done => answer,
        }
    }

    /// Something of its configuration or its hooks is new. It goes on by itself if the user agreed to exactly that before.
    async fn open_again(&self) -> Result<(), Failure> {
        match self.0.core.way_into(self.0.id, &self.0.entry).await? {
            // Another repository took its place.
            Way::Open(engine) if engine.repository.layout().common_dir != self.engine().repository.layout().common_dir => {
                Err(Failure::new(FailureKind::RepositoryGone(self.0.entry.clone())))
            }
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
        let look = self.next_look();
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
            self.remember_selection(&now);
            now.status = Some(Arc::new(status));
            now.remotes = remotes;
            now.is_rewritten = is_rewritten;
            (is_other, has_new_remotes)
        };
        self.0.core.keep_remote(self.0.id, remote.as_ref());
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

    /// Looks are numbered as they begin, so that one that took longer puts nothing old in the place of something newer.
    pub(crate) fn next_look(&self) -> u64 {
        self.0.looks.fetch_add(1, Ordering::AcqRel) + 1
    }

    /// How often it was looked.
    #[cfg(test)]
    pub(crate) fn looks(&self) -> u64 {
        self.0.looks.load(Ordering::Acquire)
    }

    pub(crate) fn keep_branches(&self, look: u64, branches: &Branches) {
        let mut now = lock(&self.0.now);
        if now.branches_look < look {
            now.branches_look = look;
            now.branches = Some(branches.clone());
        }
    }

    /// Reads the branches and the stashes, which decide with the status what is possible, and tells it.
    pub(crate) async fn look_at_branches(&self) {
        if let Err(failure) = self.all_branches().await {
            tracing::debug!(kind = kind_name(&failure), "the branches could not be read");
        }
        self.changed(Part::Refs);
    }

    /// What can be done now, for the menus and their keys. It asks nobody, so it may be called for every event: `Changed` with `Status`, `Refs`, `Settings` or
    /// `Service`, `Running` and `Accounts`.
    #[must_use]
    pub fn possible(&self) -> Possible {
        let (button, service, rules) = (self.remote_button(), self.service_of_remote(), self.known_rules());
        let now = lock(&self.0.now);
        Possible::new(&Seen {
            status: now.status.as_deref(),
            button: button.as_ref(),
            is_running: now.running.is_some(),
            branches: now.branches.as_ref(),
            service,
            rules: rules.as_ref(),
        })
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

    /// Whether everything that is only at the remote was here before a rewrite of ours, so that nobody else's work is lost there. The records of what can
    /// be taken back say it, so it is known after a restart too. What was made anew still has the content. After an undo or a reset it has not, and a
    /// commit that was pulled before can be somebody else's: then all of them have to be the user's own.
    async fn is_rewritten(&self, status: &Status) -> bool {
        let Some(upstream) = status.upstream.as_ref().filter(|upstream| upstream.exists && upstream.ahead > 0 && upstream.behind > 0)
        else {
            return false;
        };
        let Ok(undos) = self.read(|repository| async move { repository.undos().await }).await else { return false };
        let there = Revision::Ref(upstream.branch.to_ref_at(&upstream.remote));
        let rewrote = [Takes::Amend, Takes::Rebase, Takes::Rewrite, Takes::Reset, Takes::Undo];
        let mut own = None;
        for undo in undos.iter().filter(|undo| rewrote.contains(&undo.takes) && undo.branch().as_ref() == status.head.branch()) {
            let Some(before) = undo.before.clone().map(Revision::Object) else { continue };
            let (before, there) = (&before, &there);
            if let Ok((_, 0)) = self.read(|repository| async move { repository.ahead_behind(before, there).await }).await {
                if !matches!(undo.takes, Takes::Reset | Takes::Undo) {
                    return true;
                }
                let is_own = match own {
                    Some(known) => known,
                    None => *own.insert(self.are_own(there, upstream.behind).await),
                };
                if is_own {
                    return true;
                }
            }
        }
        false
    }

    /// Whether the user made all these commits, as far as their address says it, that are `there` and not here.
    async fn are_own(&self, there: &Revision, number: u32) -> bool {
        let number = usize::try_from(number).unwrap_or(usize::MAX);
        if number > OWN_LOOKED_AT {
            return false;
        }
        let only_there = &Revision::Range(Box::new(Revision::Head), Box::new(there.clone()));
        let Ok(commits) = self.read(|repository| async move { repository.log(only_there, 0, number).await }).await else { return false };
        let Ok(Some(email)) = self.identity().await.map(|identity| identity.email.map(|found| found.value)) else { return false };
        commits.len() == number && commits.iter().all(|commit| commit.author.person.email.eq_ignore_ascii_case(&email))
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

    /// What the user asked for that runs now, for the toolbar and for whatever has to wait for it. A fetch in the background is none: whatever the user does
    /// meanwhile goes first.
    #[must_use]
    pub fn running(&self) -> Option<Running> {
        lock(&self.0.now).running.clone()
    }

    /// What the hooks of the command that runs have said so far, or else those of the last one that the user gave: the last 200 lines, as plain text without
    /// secrets. Before them, or where some are missing, a line in square brackets says how many were left out. They stay after it ended, since they say why a hook refused. New ones come as [`Event::Running`], a few times a second at most.
    #[must_use]
    pub fn hook_lines(&self) -> Vec<String> {
        lock(&self.0.now).said.lines()
    }

    /// How many runs of `git` at the host of a Flatpak do not answer while something waits for them. They may still write, so it goes on waiting; the user should
    /// hear of it. Always 0 elsewhere. Another number comes as [`Event::Running`].
    #[must_use]
    pub fn unanswered(&self) -> usize {
        lock(&self.0.now).unanswered
    }

    /// The remote that the button, new branches and the service go by.
    #[must_use]
    pub fn remote(&self) -> Option<Remote> {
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
        // Before anything is waited for: this is what the user saw.
        let (repo, taken) = (self.clone(), self.taken());
        let work = async move {
            let waits = Waits::new(&repo, command.words());
            let turn = tokio::select! {
                biased;
                () = stop.cancelled() => return Err(Failure::new(FailureKind::Cancelled)),
                turn = repo.0.turns.take() => turn,
            };
            let ready = repo.ready().await?;
            Box::pin(repo.work(&command, &taken, ready, stop, Who::User(waits), turn)).await
        };
        self.0.core.writes.spawn(work).await.map_err(|error| fell(&error))?
    }

    /// A command that nobody asked for. It shows no dialog and nothing of itself, runs only while the user wants nothing done, and stops when the repository is
    /// left. None if it gave way to the user: then nothing was done, or a part that is right by itself, and it may be tried again.
    pub(crate) async fn run_unasked(&self, command: Command) -> Result<Option<Outcome>, Failure> {
        let (repo, taken, stop) = (self.clone(), self.taken(), self.0.left.child_token());
        let work = async move {
            // Outside the turn, so that nobody waits for it.
            let ready = repo.ready().await?;
            // The user may have begun something and ended it meanwhile.
            if repo.background_rests().is_some() {
                return Ok(None);
            }
            let Some(turn) = repo.0.turns.take_quietly(&stop) else { return Ok(None) };
            match Box::pin(repo.work(&command, &taken, ready, stop.clone(), Who::Nobody, turn)).await {
                Err(_) if stop.is_cancelled() && !repo.0.left.is_cancelled() => Ok(None),
                answer => answer.map(Some),
            }
        };
        self.0.core.writes.spawn(work).await.map_err(|error| fell(&error))?
    }

    /// How long something in the background leaves the user alone from now on. None if it may begin.
    pub(crate) fn background_rests(&self) -> Option<Duration> {
        self.0.turns.rest()
    }

    /// What every command has to know first. It also looks whether there is something new that nobody agreed to; later than here nothing is done twice.
    async fn ready(&self) -> Result<Ready, Failure> {
        self.engine().is_there().await?;
        let remotes = match self.engine().repository.remotes().await {
            Err(failure) if failure.kind == FailureKind::NotTrusted => {
                self.open_again().await?;
                self.engine().repository.remotes().await?
            }
            remotes => remotes?,
        };
        let engine = self.engine();
        let ssh =
            *self.0.ssh.get_or_init(|| async { engine.repository.ssh_version().await.map_or(Ssh::Missing, |text| Ssh::read(&text)) }).await;
        Ok(Ready { engine, remotes, ssh, git: self.0.core.git().await? })
    }

    /// Does it with the turn, which is given back at the end. Whoever wants it while this runs in the background gets it as soon as git has ended.
    async fn work(
        &self,
        command: &Command,
        taken: &Taken,
        ready: Ready,
        stop: CancellationToken,
        who: Who<'_>,
        turn: Turn,
    ) -> Result<Outcome, Failure> {
        let Ready { engine, remotes, ssh, git } = ready;
        let (asks, given_up) = (matches!(who, Who::User(_)), stop.clone());
        let (sender, progress) = mpsc::unbounded_channel();
        let (speaker, lines) = mpsc::channel(HEARD);
        // What runs in the background takes nothing away that the user may be reading.
        let speaker = asks.then_some(speaker);
        let line = Line { git: git.clone(), ssh, asks, loosens: engine.loosens, stop, progress: sender, lines: speaker };
        // Each remote that is fetched gets its own, as it may belong to another account.
        let is_fetch = matches!(command, Command::Fetch(_));
        let addresses = if is_fetch { Vec::new() } else { addresses_of(command, &remotes, taken.status()) };
        let (control, attended) =
            if is_fetch { (Control::default(), None) } else { line.to(self, addresses.clone(), command.may_reach_a_remote())? };
        let begun = Begun::new(self, who);
        let answer = self
            .along(Box::pin(self.perform_whole(command, taken, &line, &engine.repository, &control)), &git, asks, progress, lines)
            .await;
        if let Some(attended) = attended {
            attended.finish().await;
        }
        // A fetch has compared each of its remotes by itself.
        let answer = if is_fetch { answer } else { answer_compared(answer, &addresses) };
        drop(begun);
        // The answer is about a repository that the window can show. What fails here comes again with the next question.
        let looks = async {
            if let Err(failure) = self.refresh().await {
                tracing::debug!(kind = kind_name(&failure), "not read after a command");
            }
            self.look_at_branches().await;
        };
        tokio::select! {
            biased;
            // Whoever wants the turn looks by themselves later, or moves the folder away, which Windows does only while no program is in it.
            () = given_up.cancelled(), if !asks => {}
            () = looks => {}
        }
        if answer.is_ok() && matches!(command, Command::Fetch(_) | Command::Pull(_) | Command::PullInto(..)) {
            self.0.turns.went_through();
        } else if !asks && answer.is_err() && given_up.is_cancelled() && !self.0.left.is_cancelled() {
            self.0.turns.was_stopped();
        }
        drop(turn);
        if let Err(failure) = &answer {
            tracing::info!(kind = kind_name(failure), "a command failed");
            // What the service told of its rules is out of date, or they are known by this alone.
            if matches!(failure.kind, FailureKind::RefusedByRule(_)) {
                self.rules_may_be_new();
            }
        } else if matches!(
            command,
            Command::Fetch(_)
                | Command::Pull(_)
                | Command::PullInto(..)
                | Command::Push { .. }
                | Command::ForcePush { .. }
                | Command::Publish(..)
        ) {
            self.ask_service_soon();
        }
        answer
    }

    /// Goes along with what runs, and tells what is heard of it.
    async fn along<T>(
        &self,
        work: impl Future<Output = T>,
        git: &Git,
        asks: bool,
        mut progress: mpsc::UnboundedReceiver<Progress>,
        mut lines: mpsc::Receiver<String>,
    ) -> T {
        let mut work = std::pin::pin!(work);
        // When there may be news again, and whether there is something to tell then.
        let (mut next, mut is_behind) = (Instant::now(), false);
        let mut looks = interval(SILENCE);
        let answer = loop {
            tokio::select! {
                answer = &mut work => break answer,
                Some(progress) = progress.recv() => {
                    // A command of the user may wait already, and this is nothing of it.
                    if asks && let Some(running) = &mut lock(&self.0.now).running {
                        running.progress = Some(progress);
                        is_behind = true;
                    }
                }
                Some(line) = lines.recv() => {
                    lock(&self.0.now).said.add(line);
                    is_behind = true;
                }
                () = sleep_until(next), if is_behind => {
                    (next, is_behind) = (Instant::now() + PROGRESS, false);
                    self.tell(Event::Running(self.0.id));
                }
                _ = looks.tick() => {
                    let silent = git.unanswered();
                    let is_new = {
                        let mut now = lock(&self.0.now);
                        // As long as the user waits for nothing, there is nothing to hear of.
                        let silent = if now.running.is_some() { silent } else { 0 };
                        std::mem::replace(&mut now.unanswered, silent) != silent
                    };
                    if is_new {
                        self.tell(Event::Running(self.0.id));
                    }
                }
            }
        };
        // Its last words can come together with its end.
        while let Ok(line) = lines.try_recv() {
            lock(&self.0.now).said.add(line);
        }
        answer
    }

    /// The account whose sign-in belongs to these remotes: for what the service is asked.
    pub(crate) fn account_of(&self, remotes: &[Remote]) -> Option<AccountId> {
        let addresses: Vec<_> = remotes.iter().filter_map(|remote| remote.fetch.clone()).collect();
        self.among_accounts(|chosen, accounts| services::account_for(chosen, &addresses, accounts))
    }

    /// The account whose sign-in git gets for these addresses. One that was chosen gets there only if one of them is at its server.
    pub(crate) fn account_at(&self, addresses: &[RemoteAddress]) -> Option<AccountId> {
        self.among_accounts(|chosen, accounts| services::account_at(chosen, addresses, accounts))
    }

    fn among_accounts<T>(&self, choose: impl FnOnce(Option<&AccountId>, &[Account]) -> T) -> T {
        let state = self.0.core.parts.store.state();
        let chosen = state.repository(self.0.id).and_then(|saved| saved.account.as_ref()).map(|choice| choice.id.clone());
        let accounts: Vec<_> = state.accounts().iter().map(|saved| saved.account.clone()).collect();
        choose(chosen.as_ref(), &accounts)
    }

    /// Keeps the watch, so that our own commands hold it.
    pub(crate) fn keep_watch(&self, watch: Watch) {
        *lock(&self.0.watch) = Some(watch);
        // The window may have been hidden while it started.
        self.set_seen(self.is_seen());
    }
}

/// What [`Repo::ready`] found.
struct Ready {
    engine: Engine,
    remotes: Vec<Remote>,
    ssh: Ssh,
    git: Git,
}

/// Who asked for it.
enum Who<'a> {
    /// They may be asked something, as they wait for it, and the interface shows it.
    User(Waits<'a>),
    /// It runs in the background.
    Nobody,
}

/// The user asked for something that has not ended. If nothing else of theirs runs, it is told as running at once: what it waits for is then only something in
/// the background that is being stopped, and pressing again would do it twice. Of several the next one is told as soon as the one before it has ended.
struct Waits<'a> {
    repo: &'a Repo,
    number: u64,
}

impl<'a> Waits<'a> {
    fn new(repo: &'a Repo, words: String) -> Self {
        let (number, is_told) = {
            let mut now = lock(&repo.0.now);
            now.last_number += 1;
            let number = now.last_number;
            now.asked_for.insert(number, words);
            (number, now.running.is_none() && now.begins(number))
        };
        if is_told {
            repo.tell(Event::Running(repo.0.id));
        }
        Self { repo, number }
    }
}

impl Drop for Waits<'_> {
    fn drop(&mut self) {
        let is_told = lock(&self.repo.0.now).ends(self.number);
        if is_told {
            self.repo.tell(Event::Running(self.repo.0.id));
        }
    }
}

impl Now {
    /// This command of the user's is the one that runs, and it has said nothing yet. False if that was told before and nothing that was said before it is still to be read.
    fn begins(&mut self, number: u64) -> bool {
        let was_said = !std::mem::take(&mut self.said).lines().is_empty();
        if self.running.is_some() && self.running_of == number {
            return was_said;
        }
        let words = self.asked_for.get(&number).cloned().unwrap_or_default();
        (self.running, self.running_of) = (Some(Running { words, progress: None }), number);
        true
    }

    /// It has ended or was given up. The next one that waits takes its place at once, so that nothing looks free in between; what the hooks of this one said
    /// stays until that one has its turn. False if another one is the one that runs.
    fn ends(&mut self, number: u64) -> bool {
        self.asked_for.remove(&number);
        if self.running.is_none() || self.running_of != number {
            return false;
        }
        self.running = self.asked_for.first_key_value().map(|(next, words)| {
            self.running_of = *next;
            Running { words: words.clone(), progress: None }
        });
        true
    }
}

/// While this is there, something writes. At its end, whatever ended it, questions that were on their way are asked again.
struct Begun<'a> {
    repo: &'a Repo,
    /// Of the user's own command, whose end is told with it.
    waits: Option<Waits<'a>>,
    /// What the user's own command changes is looked at once, at its end. In the background the watch goes on, as the user may be at work for as long as the
    /// network takes.
    _held: Option<Hold>,
}

impl<'a> Begun<'a> {
    fn new(repo: &'a Repo, who: Who<'a>) -> Self {
        let Who::User(waits) = who else { return Self { repo, waits: None, _held: None } };
        let held = lock(&repo.0.watch).as_ref().map(Watch::hold);
        let is_new = lock(&repo.0.now).begins(waits.number);
        if is_new {
            repo.tell(Event::Running(repo.0.id));
        }
        Self { repo, waits: Some(waits), _held: held }
    }
}

impl Drop for Begun<'_> {
    fn drop(&mut self) {
        // Before the end is told: whoever hears of it asks.
        self.repo.0.ended.fetch_add(1, Ordering::AcqRel);
        let was_silent = std::mem::take(&mut lock(&self.repo.0.now).unanswered) > 0;
        if was_silent && self.waits.is_none() {
            self.repo.tell(Event::Running(self.repo.0.id));
        }
    }
}

/// Nowhere in an answer a server is named that none of these remotes is at ([`questions::compared`]).
pub(crate) fn answer_compared(answer: Result<Outcome, Failure>, remotes: &[RemoteAddress]) -> Result<Outcome, Failure> {
    match answer {
        Ok(Outcome::Done(mut done)) => {
            for note in &mut done.notes {
                note.failure = note.failure.take().map(|failure| questions::compared(failure, remotes));
            }
            Ok(Outcome::Done(done))
        }
        Ok(Outcome::Ask(Ask::Solve { conflicts, why })) => {
            Ok(Outcome::Ask(Ask::Solve { conflicts, why: why.map(|failure| questions::compared(failure, remotes)) }))
        }
        answer => answer.map_err(|failure| questions::compared(failure, remotes)),
    }
}

/// The kind without what is in it: names and paths stay out of the log.
pub(crate) fn kind_name(failure: &Failure) -> String {
    let whole = format!("{:?}", failure.kind);
    whole.split(['(', ' ']).next().unwrap_or_default().to_owned()
}

/// The remote a repository goes by: that of the branch, else `origin`, else the first.
pub(crate) fn the_remote(remotes: &[Remote], status: &Status) -> Option<RemoteName> {
    let has = |name: &RemoteName| remotes.iter().any(|remote| remote.name == *name);
    let of_branch = status.upstream.as_ref().map(|upstream| upstream.remote.clone()).filter(has);
    of_branch.or_else(|| Some(RemoteName::origin()).filter(has)).or_else(|| Some(remotes.first()?.name.clone()))
}

#[cfg(test)]
mod tests {
    use asya_for_git_model::{BranchName, Head, Upstream};
    use asya_for_git_store::Draft;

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

    /// It waits for its turn, and the user goes on choosing and typing.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_commit_is_what_was_seen_when_it_was_asked_for() {
        let yard = crate::common::yard();
        let root = yard.boat("lamp", &[("a", "one\n"), ("b", "one\n")]);
        std::fs::write(root.join("a"), "two\n").unwrap();
        std::fs::write(root.join("b"), "two\n").unwrap();
        let repo = yard.open(&root).await;
        repo.keep_draft(Draft::new("Both", "", Vec::new()));
        let other = repo.0.turns.take().await;
        let mut work = std::pin::pin!(repo.run(crate::common::commit("Both"), CancellationToken::new()));
        assert!(tokio::time::timeout(std::time::Duration::from_millis(20), &mut work).await.is_err());
        repo.choose(&[crate::common::path("b")], false);
        repo.keep_draft(Draft::new("The next one", "", Vec::new()));
        drop(other);
        assert!(matches!(work.await, Ok(Outcome::Done(_))));
        assert_eq!(yard.git(&root, &["show", "--format=%s", "--name-only"]), "Both\n\na\nb");
        assert_eq!(repo.draft().map(|draft| draft.summary), Some("The next one".to_owned()));
    }

    /// What it waits for is only being stopped, so the button shows at once that it was heard, and a second press counts for nothing.
    #[tokio::test(flavor = "multi_thread")]
    async fn what_waits_for_the_background_is_told_as_running() {
        let yard = crate::common::yard();
        let repo = yard.open(&yard.boat("lamp", &[("a", "one\n")])).await;
        let (asked_to_end, stop) = (CancellationToken::new(), CancellationToken::new());
        let quiet = repo.0.turns.take_quietly(&asked_to_end).unwrap();
        assert!(repo.running().is_none());
        let waiting = tokio::spawn({
            let (repo, stop) = (repo.clone(), stop.clone());
            async move { repo.run(crate::common::commit("Waits"), stop).await }
        });
        yard.until(|| repo.running().is_some()).await;
        assert_eq!(repo.running().unwrap().words, "Committing");
        asked_to_end.cancelled().await;
        // The user thinks better of it before the turn comes.
        stop.cancel();
        assert_eq!(waiting.await.unwrap().unwrap_err().kind, FailureKind::Cancelled);
        assert!(repo.running().is_none());
        drop(quiet);
        let name = asya_for_git_model::TagName::new("v1").unwrap();
        let at = repo.status().and_then(|status| status.head.commit().cloned()).unwrap();
        crate::common::done(&repo, Command::CreateTag { name, at, message: None }).await;
        assert!(repo.running().is_none());
    }

    /// Of several only one is shown, the end of each is its own, and between two of them nothing looks free.
    #[test]
    fn what_runs_is_known_by_its_number() {
        let asked_for = [(1, "First".to_owned()), (2, "Second".to_owned()), (3, "Third".to_owned())].into();
        let mut now = Now { asked_for, ..Now::default() };
        let runs = |now: &Now| now.running.as_ref().map(|running| running.words.clone());
        assert!(now.begins(1) && !now.begins(1));
        now.said.add("what its hook says".into());
        assert!(!now.ends(2), "the second was given up while it waited");
        assert_eq!(runs(&now).as_deref(), Some("First"));
        assert!(now.ends(1) && !now.ends(1));
        assert_eq!(runs(&now).as_deref(), Some("Third"));
        assert!(!now.said.lines().is_empty(), "why the first was refused can still be read");
        assert!(now.begins(3) && now.said.lines().is_empty(), "that they are gone is told too");
        assert!(!now.begins(3), "and once only");
        assert!(now.ends(3) && runs(&now).is_none() && now.asked_for.is_empty());
    }

    /// One after the other is pressed while the first waits. Until the last has ended, something runs.
    #[tokio::test(flavor = "multi_thread")]
    async fn between_two_commands_something_runs() {
        let yard = crate::common::yard();
        let repo = yard.open(&yard.boat("lamp", &[("a", "one\n")])).await;
        let at = repo.status().and_then(|status| status.head.commit().cloned()).unwrap();
        let tag = |name: &str| {
            let (repo, name) = (repo.clone(), asya_for_git_model::TagName::new(name).unwrap());
            let command = Command::CreateTag { name, at: at.clone(), message: None };
            tokio::spawn(async move { crate::common::done(&repo, command).await })
        };
        let asked_for = || lock(&repo.0.now).asked_for.len();
        let turn = repo.0.turns.take().await;
        let first = tag("v1");
        yard.until(|| asked_for() == 1).await;
        let second = tag("v2");
        yard.until(|| asked_for() == 2).await;
        drop(turn);
        loop {
            let (waiting, runs) = {
                let now = lock(&repo.0.now);
                (now.asked_for.len(), now.running.is_some())
            };
            assert_eq!(runs, waiting > 0);
            if waiting == 0 {
                break;
            }
            tokio::task::yield_now().await;
        }
        first.await.unwrap();
        second.await.unwrap();
        assert_eq!(yard.git(&repo.folder(), &["tag"]), "v1\nv2");
    }

    /// The work of a command fell. The next one has its turn all the same, and nothing is told as running for ever.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_command_that_fell_keeps_nobody_away() {
        let yard = crate::common::yard();
        let repo = yard.open(&yard.boat("lamp", &[("a", "one\n")])).await;
        let fell = tokio::spawn({
            let repo = repo.clone();
            async move {
                let waits = Waits::new(&repo, "Falling".into());
                let _turn = repo.0.turns.take().await;
                let _begun = Begun::new(&repo, Who::User(waits));
                panic!("{}", repo.running().unwrap().words);
            }
        });
        let said = fell.await.unwrap_err().into_panic();
        assert_eq!(said.downcast_ref::<String>().map(String::as_str), Some("Falling"));
        assert!(repo.running().is_none());
        let at = repo.status().and_then(|status| status.head.commit().cloned()).unwrap();
        let name = asya_for_git_model::TagName::new("v1").unwrap();
        crate::common::done(&repo, Command::CreateTag { name, at, message: None }).await;
    }

    #[test]
    fn a_server_is_named_only_if_a_remote_is_there() {
        let remotes = [RemoteAddress::parse("ssh://git@boats.example/harbour/lamp.git").unwrap()];
        let changed = |host: &str| Failure::new(FailureKind::HostChanged(host.into()));
        let compared = |host: &str| answer_compared(Err(changed(host)), &remotes).unwrap_err();
        assert_eq!((compared("boats.example"), compared("other.example")), (changed("boats.example"), changed("")));
        // What failed beside it is told too.
        let note = |host: &str| crate::Note { text: "The branch is still there.".into(), failure: Some(changed(host)) };
        let done = |notes| Outcome::Done(crate::Done { notes, ..crate::Done::default() });
        let answer = answer_compared(Ok(done(vec![note("other.example"), note("boats.example")])), &remotes);
        assert_eq!(answer, Ok(done(vec![note(""), note("boats.example")])));
        let solve = |host: &str| Outcome::Ask(Ask::Solve { conflicts: Vec::new(), why: Some(changed(host)) });
        assert_eq!(answer_compared(Ok(solve("other.example")), &remotes), Ok(solve("")));
    }

    #[test]
    fn the_log_gets_no_names() {
        let failure = Failure::new(FailureKind::WouldOverwrite(vec![RepoPath::new("secret/plan.md").unwrap()]));
        assert_eq!(kind_name(&failure), "WouldOverwrite");
        assert_eq!(kind_name(&Failure::new(FailureKind::Offline)), "Offline");
    }
}
