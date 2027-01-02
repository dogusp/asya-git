//! Keeping an open repository fresh: the watch on its folders with what git ignores, and the fetch now and then.

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use asya_for_git_git::IgnoredPaths;
use asya_for_git_model::{FailureKind, RepoPath};
use asya_for_git_watch::{self as watch, Changes, Event as Seen, Ignores, Options, Watch};
use tokio::time::{Instant, sleep, sleep_until};

use crate::{Command, Event, Repo, lock, repo::kind_name};

/// What is ignored is asked at most this often while files come and go. It takes as long as a look at the status.
const IGNORED_EVERY: Duration = Duration::from_secs(30);
/// How old the last fetch is when the next one is due, as in GitHub Desktop.
const FETCH_EVERY: Duration = Duration::from_hours(1);
/// How often it is looked whether one is due.
const FETCH_LOOK: Duration = Duration::from_mins(5);
/// While something of the user's goes on, it is looked again after this. Once it has ended, their rest counts ([`Turns`](crate::turns::Turns)).
const FETCH_AGAIN: Duration = Duration::from_mins(1);

/// What is ignored, for the watcher's own thread.
type Known = Arc<Mutex<Arc<IgnoredPaths>>>;

/// Does `step` after `wait`, and again after as long as it says.
pub(crate) async fn again_and_again<F: Future<Output = Duration>>(mut wait: Duration, mut step: impl FnMut() -> F) {
    loop {
        sleep(wait).await;
        wait = step().await;
    }
}

/// When git is asked again what it ignores. New rules, another branch or other settings count at once; a folder that came may be ignored too, and a file in
/// an ignored one may be followed now, but that can wait.
fn ask_at(changes: Changes, is_poll: bool, asked: Instant, now: Instant, before: Option<Instant>) -> Option<Instant> {
    let has = |kinds: &[Changes]| kinds.iter().any(|kind| changes.contains(*kind));
    if !is_poll && has(&[Changes::IGNORE_RULES, Changes::HEAD, Changes::CONFIGURATION]) {
        Some(now)
    } else if has(&[Changes::WORKING_TREE, Changes::INDEX]) {
        before.or_else(|| Some(now.max(asked + IGNORED_EVERY)))
    } else {
        before
    }
}

/// Whether the remotes are to be asked, when they were asked so long ago or never.
fn is_fetch_due(age: Option<Duration>, is_wanted: bool) -> bool {
    is_wanted && age.is_none_or(|age| age >= FETCH_EVERY)
}

impl Repo {
    /// Keeps what is known fresh until the folder is gone. Where the system does not tell of changes, it is looked now and then.
    pub(crate) async fn follow(&self) {
        let layout = self.engine().repository.layout().clone();
        let layout = watch::Layout { worktree: layout.root, git_dir: layout.git_dir, common_dir: layout.common_dir };
        let known = Known::default();
        self.ask_ignored(&known, None).await;
        let ignores: Ignores = Arc::new({
            let known = Arc::clone(&known);
            move |path: &RepoPath, is_folder| lock(&known).has(path, is_folder)
        });
        let (watch, mut events) = match watch::start(layout, ignores, Options::default()).await {
            Ok(started) => started,
            Err(error) => {
                tracing::debug!(%error, "why it is not watched");
                tracing::warn!("the repository is not watched, so it is looked at now and then");
                self.look_now_and_then().await;
                return;
            }
        };
        self.keep_watch(watch.clone());
        // What changed between the first look and the start of the watch was told by nobody.
        if !self.look_after(Changes::ALL).await {
            return;
        }
        let mut asked = Instant::now();
        let mut ask_again = Some(asked + IGNORED_EVERY);
        loop {
            let event = tokio::select! {
                event = events.next() => event,
                () = sleep_until(ask_again.unwrap_or(asked)), if ask_again.is_some() => {
                    self.ask_ignored(&known, Some(&watch)).await;
                    (asked, ask_again) = (Instant::now(), None);
                    continue;
                }
            };
            let (changes, is_poll) = match event {
                Some(Seen::Changed(changes)) => (changes, false),
                Some(Seen::Poll) => (Changes::ALL, true),
                Some(Seen::Reach(reach)) => {
                    tracing::debug!(?reach, "how much is watched");
                    continue;
                }
                Some(Seen::Gone) => {
                    self.gone();
                    return;
                }
                None => return,
            };
            ask_again = ask_at(changes, is_poll, asked, Instant::now(), ask_again);
            if !self.look_after(changes).await {
                return;
            }
        }
    }

    /// In place of a watch.
    async fn look_now_and_then(&self) {
        loop {
            sleep(Options::default().poll).await;
            if self.is_seen() && !self.look_after(Changes::ALL).await {
                return;
            }
        }
    }

    /// Its folder is gone. That of another worktree says nothing about the repository itself.
    fn gone(&self) {
        let (id, entry) = (self.0.id, self.0.entry.clone());
        self.0.core.change_saved(id, |saved| saved.missing |= saved.folder == entry);
        self.tell(Event::Gone(id));
        self.tell(Event::List);
    }

    /// Something changed, by somebody else or by us. False if the folder is gone.
    async fn look_after(&self, changes: Changes) -> bool {
        self.engine().repository.changed_outside();
        match self.refresh().await {
            Ok(()) => {}
            Err(failure) if matches!(failure.kind, FailureKind::RepositoryGone(_)) => {
                self.gone();
                return false;
            }
            // It was told, or ends.
            Err(failure) if matches!(failure.kind, FailureKind::NotTrusted | FailureKind::Cancelled) => {}
            Err(failure) => self.tell(Event::Background(Some(self.0.id), failure)),
        }
        if [Changes::REFS, Changes::HEAD, Changes::WORKTREES].into_iter().any(|kind| changes.contains(kind)) {
            self.look_at_branches().await;
        }
        true
    }

    /// Asks git what it ignores, and tells the watch if it is another list of folders. If git does not say it, what was known stays.
    async fn ask_ignored(&self, known: &Known, watch: Option<&Watch>) {
        let now = match self.read(|repository| async move { repository.ignored_paths().await }).await {
            Ok(now) => Arc::new(now),
            Err(failure) => {
                tracing::debug!(kind = kind_name(&failure), "what is ignored is not known");
                return;
            }
        };
        let before = std::mem::replace(&mut *lock(known), Arc::clone(&now));
        if let Some(watch) = watch.filter(|_| !before.has_same_folders(&now)) {
            watch.rules_changed();
        }
    }

    /// Fetches once an hour or so, if the setting allows it. It tells nothing but what is new, and that nobody answers. Whatever the user does goes first: then it
    /// is stopped and comes again when they rest.
    pub(crate) async fn fetch_now_and_then(&self) {
        again_and_again(Duration::from_secs(30), || self.fetch_if_due(self.0.core.parts.store.settings().advanced.background_fetch)).await;
    }

    /// Fetches if it is time and the user rests, and says when to look again.
    async fn fetch_if_due(&self, is_wanted: bool) -> Duration {
        let age = self.fetched().and_then(|moment| moment.time().elapsed().ok());
        let is_due = is_fetch_due(age, is_wanted);
        let Some(remote) = self.remote().filter(|_| is_due) else { return FETCH_LOOK };
        if let Some(rest) = self.background_rests() {
            return rest;
        }
        match self.run_unasked(Command::Fetch(Some(remote.name))).await {
            Ok(Some(_)) => {}
            Ok(None) => {
                tracing::debug!("the fetch in the background gave way");
                return self.background_rests().unwrap_or(FETCH_AGAIN);
            }
            Err(failure) => {
                tracing::info!(kind = kind_name(&failure), "not fetched in the background");
                // That is said by the toolbar alone, and a missing sign-in by the event of its own.
                if failure.kind == FailureKind::Offline {
                    self.tell(Event::Background(Some(self.0.id), failure));
                }
            }
        }
        FETCH_LOOK
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_rules_count_at_once_and_new_folders_can_wait() {
        let asked = Instant::now();
        let now = asked + Duration::from_secs(1);
        let later = asked + IGNORED_EVERY;
        let at = |changes, before| ask_at(changes, false, asked, now, before);
        assert_eq!(at(Changes::IGNORE_RULES | Changes::WORKING_TREE, Some(later)), Some(now));
        assert_eq!(at(Changes::HEAD, None), Some(now));
        assert_eq!(at(Changes::WORKING_TREE, None), Some(later));
        assert_eq!(at(Changes::REFS, None), None);
        // A time that was set is not put off by what comes meanwhile.
        assert_eq!(ask_at(Changes::WORKING_TREE, false, asked, later + FETCH_LOOK, Some(later)), Some(later));
        // Where nothing tells of changes, each look says "everything", which is no reason to hurry.
        assert_eq!(ask_at(Changes::ALL, true, asked, now, None), Some(later));
    }

    #[test]
    fn a_fetch_is_due_after_an_hour_if_it_is_wanted() {
        assert!(is_fetch_due(None, true) && is_fetch_due(Some(FETCH_EVERY), true));
        assert!(!is_fetch_due(Some(FETCH_EVERY.saturating_sub(Duration::from_secs(1))), true));
        assert!(!is_fetch_due(None, false));
    }

    /// A build writes thousands of files that git ignores. None of them is a reason to look at the repository.
    #[tokio::test(flavor = "multi_thread")]
    async fn what_git_ignores_wakes_nobody() {
        let yard = crate::common::yard();
        let root = yard.boat("lamp", &[(".gitignore", "build/\n"), ("a", "one\n")]);
        std::fs::create_dir(root.join("build")).unwrap();
        std::fs::write(root.join("build/0"), "0").unwrap();
        let repo = yard.open(&root).await;
        // Until the watch is there and has nothing more to say about the start.
        let mut before = 0;
        while before != repo.looks() {
            before = repo.looks();
            sleep(Duration::from_secs(3)).await;
        }
        for number in 1..200 {
            std::fs::write(root.join(format!("build/{number}")), "0").unwrap();
        }
        sleep(Duration::from_secs(3)).await;
        assert_eq!(repo.looks(), before);
        std::fs::write(root.join("a"), "two\n").unwrap();
        yard.until(|| repo.status().is_some_and(|status| !status.is_clean())).await;
    }

    /// Where the system does not tell of changes, they are found all the same, a while later.
    #[tokio::test]
    async fn without_a_watch_it_is_looked_now_and_then() {
        let yard = crate::common::yard();
        let root = yard.boat("lamp", &[("a", "one\n")]);
        let repo = yard.open(&root).await;
        repo.stop_following().await;
        std::fs::write(root.join("a"), "two\n").unwrap();
        assert!(repo.status().unwrap().is_clean());
        tokio::time::pause();
        let looking = tokio::spawn({
            let repo = repo.clone();
            async move { repo.look_now_and_then().await }
        });
        tokio::task::yield_now().await;
        tokio::time::advance(Options::default().poll + Duration::from_millis(1)).await;
        tokio::time::resume();
        yard.until(|| !repo.status().unwrap().is_clean()).await;
        looking.abort();
    }

    /// Half a minute after the start what was never fetched is asked for, without a word of the user.
    #[tokio::test]
    async fn what_is_new_at_the_remote_comes_by_itself() {
        let yard = crate::common::yard();
        let (far, root) = (yard.boat("far", &[("a", "one\n")]), yard.boat("lamp", &[]));
        let repo = yard.open(&root).await;
        repo.stop_following().await;
        let address = asya_for_git_model::RemoteAddress::parse(far.to_str().unwrap()).unwrap();
        let add = Command::AddRemote(asya_for_git_model::RemoteName::origin(), address);
        crate::common::done(&repo, add).await;
        assert!(repo.fetched().is_none());
        // The remote was added just now, and nobody is disturbed that early.
        assert!(repo.background_rests().is_some());
        repo.0.turns.rested();
        // What waits is the one that the repository began when it was opened.
        tokio::time::pause();
        tokio::time::advance(Duration::from_millis(30_001)).await;
        tokio::time::resume();
        yard.until(|| repo.fetched().is_some()).await;
        assert_eq!(yard.git(&root, &["rev-parse", "origin/main"]), yard.git(&far, &["rev-parse", "main"]));
    }

    /// A repository whose remote is reached through a stand-in for `ssh`. While the file `silent` is there, the other side never says a word, and the file
    /// `reached` tells that it was called; while `away` is there, nobody listens. The fetch that the repository begins by itself is turned off, so that only those of
    /// the test run, however long it takes; and the user has done nothing for long.
    #[cfg(unix)]
    async fn with_a_silent_remote() -> (crate::common::Yard, std::path::PathBuf, Repo) {
        let yard = crate::common::yard();
        yard.store.change_settings(|settings| settings.advanced.background_fetch = false);
        let (far, root) = (yard.boat("far", &[("a", "one\n")]), yard.boat("lamp", &[("b", "one\n")]));
        std::fs::create_dir(yard.path("bin")).unwrap();
        let ssh = yard.path("bin/ssh");
        let script = format!(
            "#!/bin/sh\nif [ \"$1\" = -V ]; then echo 'OpenSSH_9.9p1, OpenSSL' >&2; exit 0; fi\n\
             if [ -e '{away}' ]; then echo 'ssh: connect to host boats.example port 22: Connection refused' >&2; exit 255; fi\n\
             if [ -e '{silent}' ]; then : > '{reached}'; exec sleep 60; fi\nexec git upload-pack '{far}'\n",
            away = yard.path("away").display(),
            silent = yard.path("silent").display(),
            reached = yard.path("reached").display(),
            far = far.join(".git").display(),
        );
        std::fs::write(&ssh, script).unwrap();
        crate::common::can_run(&ssh);
        yard.configure(&format!("[core]\n\tsshCommand = {}\n", ssh.display()));
        let repo = yard.open(&root).await;
        let address = asya_for_git_model::RemoteAddress::parse("ssh://git@boats.example/harbour/far.git").unwrap();
        crate::common::done(&repo, Command::AddRemote(asya_for_git_model::RemoteName::origin(), address)).await;
        repo.0.turns.rested();
        (yard, root, repo)
    }

    /// The locks that are left in a folder.
    #[cfg(unix)]
    fn locks(folder: &std::path::Path) -> Vec<std::path::PathBuf> {
        let mut found = Vec::new();
        for entry in std::fs::read_dir(folder).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                found.extend(locks(&entry.path()));
            } else if entry.path().extension().is_some_and(|end| end == "lock") {
                found.push(entry.path());
            }
        }
        found
    }

    #[cfg(unix)]
    fn told_of_running(yard: &crate::common::Yard) -> usize {
        yard.events.lock().unwrap().iter().filter(|event| matches!(event, Event::Running(_))).count()
    }

    /// The network is there and the server says nothing. The user commits meanwhile, as if nothing ran.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn a_commit_never_waits_for_a_fetch_in_the_background() {
        // Far less than the silence of the server.
        const SOON: Duration = Duration::from_secs(20);
        let (yard, root, repo) = with_a_silent_remote().await;
        std::fs::write(yard.path("silent"), "").unwrap();
        let before = told_of_running(&yard);
        let fetching = tokio::spawn({
            let repo = repo.clone();
            async move { repo.fetch_if_due(true).await }
        });
        yard.until(|| yard.path("reached").exists()).await;
        // It takes nothing away from the user, and what they do in their files is still seen.
        assert!(repo.running().is_none() && repo.possible().can(crate::Action::Fetch));
        std::fs::write(root.join("b"), "two\n").unwrap();
        yard.until(|| repo.status().is_some_and(|status| !status.is_clean())).await;
        assert!(!fetching.is_finished());
        assert_eq!(told_of_running(&yard), before);

        let commit = crate::common::commit("Meanwhile");
        tokio::time::timeout(SOON, crate::common::done(&repo, commit)).await.unwrap();
        assert_eq!(yard.git(&root, &["log", "-1", "--format=%s"]), "Meanwhile");
        let again = tokio::time::timeout(SOON, fetching).await.unwrap().unwrap();
        // Not at once: the user is at work, and what had come already stays on the disk for a while.
        assert!(!again.is_zero() && again <= Duration::from_mins(1), "{again:?}");
        assert_eq!(repo.fetched(), None);
        assert_eq!(yard.git(&root, &["for-each-ref", "refs/remotes"]), "");
        assert_eq!(locks(&root.join(".git")), Vec::<std::path::PathBuf>::new());

        // The next time it goes through, and the commit is still there.
        std::fs::remove_file(yard.path("silent")).unwrap();
        std::fs::remove_file(yard.path("reached")).unwrap();
        assert!(repo.fetch_if_due(true).await < FETCH_LOOK && repo.fetched().is_none(), "it is too early");
        repo.0.turns.rested();
        assert_eq!(repo.fetch_if_due(true).await, FETCH_LOOK);
        assert!(repo.fetched().is_some());
        assert_eq!(yard.git(&root, &["rev-parse", "origin/main"]), yard.git(&yard.path("far"), &["rev-parse", "main"]));
        yard.git(&root, &["fsck", "--connectivity-only"]);
    }

    /// The user does not want to wait for the next time and presses "Fetch".
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn the_users_own_fetch_takes_the_place_of_one_in_the_background() {
        let (yard, root, repo) = with_a_silent_remote().await;
        std::fs::write(yard.path("silent"), "").unwrap();
        let fetching = tokio::spawn({
            let repo = repo.clone();
            async move { repo.fetch_if_due(true).await }
        });
        yard.until(|| yard.path("reached").exists()).await;
        std::fs::remove_file(yard.path("silent")).unwrap();
        crate::common::done(&repo, Command::Fetch(None)).await;
        fetching.await.unwrap();
        // It went through, so the one that was stopped counts no more. Only what the user did just now does.
        repo.0.turns.rested();
        repo.0.turns.was_stopped();
        assert!(repo.background_rests().is_some_and(|rest| rest <= Duration::from_mins(1)));
        assert_eq!(yard.git(&root, &["rev-parse", "origin/main"]), yard.git(&yard.path("far"), &["rev-parse", "main"]));
        assert_eq!(locks(&root.join(".git")), Vec::<std::path::PathBuf>::new());
        // That was just now, so the next one is not due.
        std::fs::write(yard.path("away"), "").unwrap();
        repo.0.turns.rested();
        assert_eq!(repo.fetch_if_due(true).await, FETCH_LOOK);
        assert!(!yard.events.lock().unwrap().iter().any(|event| matches!(event, Event::Background(..))));
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn a_fetch_in_the_background_ends_with_its_repository() {
        let (yard, root, repo) = with_a_silent_remote().await;
        std::fs::write(yard.path("silent"), "").unwrap();
        let fetching = tokio::spawn({
            let repo = repo.clone();
            async move { repo.run_unasked(Command::Fetch(None)).await }
        });
        yard.until(|| yard.path("reached").exists()).await;
        repo.leave();
        assert_eq!(fetching.await.unwrap().unwrap_err().kind, FailureKind::Cancelled);
        assert_eq!(locks(&root.join(".git")), Vec::<std::path::PathBuf>::new());
    }

    /// Windows moves no folder in which a program is. So what was stopped starts none any more: the look at the status after a command is left out.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn a_folder_goes_to_the_trash_while_a_fetch_in_the_background_waits() {
        const SOON: Duration = Duration::from_secs(20);
        let (yard, root, repo) = with_a_silent_remote().await;
        repo.stop_following().await;
        std::fs::write(yard.path("silent"), "").unwrap();
        let fetching = tokio::spawn({
            let repo = repo.clone();
            async move { repo.fetch_if_due(true).await }
        });
        yard.until(|| yard.path("reached").exists()).await;
        let looks = repo.looks();
        assert_eq!(tokio::time::timeout(SOON, yard.core.trash_folder(repo.id())).await.unwrap(), Ok(()));
        tokio::time::timeout(SOON, fetching).await.unwrap().unwrap();
        assert!(!root.exists() && yard.core.repositories("").is_empty());
        assert_eq!(repo.looks(), looks);
    }

    /// The toolbar says so, and nothing else.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn a_fetch_in_the_background_tells_that_nobody_answers() {
        let (yard, _, repo) = with_a_silent_remote().await;
        std::fs::write(yard.path("away"), "").unwrap();
        assert_eq!(repo.fetch_if_due(true).await, FETCH_LOOK);
        let is_offline = |event: &Event| matches!(event, Event::Background(Some(id), failure) if *id == repo.id() && failure.kind == FailureKind::Offline);
        assert!(yard.events.lock().unwrap().iter().any(is_offline));
    }

    #[tokio::test(start_paused = true)]
    async fn each_step_says_when_the_next_one_comes() {
        let begun = Instant::now();
        let steps = Mutex::new(Vec::new());
        let work = again_and_again(Duration::from_secs(30), || async {
            let mut steps = lock(&steps);
            steps.push(begun.elapsed().as_secs());
            Duration::from_secs(if steps.len() == 1 { 60 } else { 600 })
        });
        assert!(tokio::time::timeout(Duration::from_secs(1000), work).await.is_err());
        assert_eq!(*lock(&steps), [30, 90, 690]);
    }
}
