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

    /// Fetches once an hour or so, if the setting allows it. It tells nothing but what is new.
    pub(crate) async fn fetch_now_and_then(&self) {
        again_and_again(Duration::from_secs(30), || async {
            let age = self.fetched().and_then(|moment| moment.time().elapsed().ok());
            let is_due = is_fetch_due(age, self.0.core.parts.store.settings().advanced.background_fetch);
            if let Some(remote) = self.remote().filter(|_| is_due) {
                // Offline is said by the toolbar alone, and a missing sign-in by the event of its own.
                if let Err(failure) = self.run_unasked(Command::Fetch(Some(remote.name))).await {
                    tracing::info!(kind = kind_name(&failure), "not fetched in the background");
                }
            }
            FETCH_LOOK
        })
        .await;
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
        tokio::time::pause();
        let fetching = tokio::spawn({
            let repo = repo.clone();
            async move { repo.fetch_now_and_then().await }
        });
        tokio::task::yield_now().await;
        tokio::task::yield_now().await;
        tokio::time::advance(Duration::from_millis(30_001)).await;
        tokio::time::resume();
        yard.until(|| repo.fetched().is_some()).await;
        assert_eq!(yard.git(&root, &["rev-parse", "origin/main"]), yard.git(&far, &["rev-parse", "main"]));
        fetching.abort();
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
