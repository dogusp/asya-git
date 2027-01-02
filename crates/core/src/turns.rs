//! Whose turn it is to write in a repository. What the user asks for goes one after the other, in the order it was asked for. What runs in the background
//! takes its turn only while nobody else wants one, and gives it back as soon as somebody does.
//!
//! # Why a fetch in the background gives way and does not run beside
//! - The engine lets one operation at a time change a repository, all its worktrees together, and every one of them relies on it: it looks, keeps what could get
//!   lost, and then writes. A fetch beside it would move refs and take locks between those steps.
//! - Two fetches of one remote would meet, when the user presses "Fetch" or "Pull" meanwhile.
//! - Stopping a fetch loses nothing. Git writes what it knows of a remote only when all of it has come, so before that nothing has changed. Its locks are
//!   gone when its end is awaited, and the engine awaits that.
//!
//! So whoever asks waits for the end of a program on this computer, and never for the network.
//!
//! # Why it does not come again at once
//! What had come of a large fetch that was stopped stays on the disk, in `objects/pack/tmp_pack_*`, until git tidies up and the file is two weeks old. We don't
//! remove it: nothing in its name or in it says which git writes it, and it can be one in a terminal. So few are made instead. The background begins only when
//! the user has done nothing for a while, and each time it was stopped it stays away for longer, and waits for a longer rest. The first fetch that goes through,
//! whoever asked for it, ends that.

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use tokio::{sync::OwnedMutexGuard, time::Instant};
use tokio_util::sync::CancellationToken;

use crate::lock;

/// So long the user has done nothing when something in the background begins.
const REST: Duration = Duration::from_mins(1);
/// So long it stays away after it was stopped once, twice and so on, and after that always for the last of these.
const AWAY: [Duration; 4] = [Duration::from_mins(1), Duration::from_mins(5), Duration::from_mins(15), Duration::from_hours(1)];
/// However often it was stopped, no longer rest than this is waited for: a meal is one.
const LONGEST_REST: Duration = Duration::from_mins(15);

/// The turns of one repository. Copies are of the same one.
#[derive(Clone, Default)]
pub(crate) struct Turns {
    writes: Arc<tokio::sync::Mutex<()>>,
    quiet: Arc<Mutex<Quiet>>,
}

#[derive(Default)]
struct Quiet {
    /// How many of the user's wait for their turn.
    wanted: usize,
    /// Stops what has the turn in the background.
    stop: Option<CancellationToken>,
    /// When the user last asked for something, or the last of it ended.
    busy: Option<Instant>,
    /// How often the background was stopped since something went through, and when that was last.
    stopped: usize,
    stopped_at: Option<Instant>,
}

impl Quiet {
    /// When the background may begin. None if nothing speaks against it.
    fn may_begin(&self) -> Option<Instant> {
        let away = self.stopped.checked_sub(1).map(|last| AWAY[last.min(AWAY.len() - 1)]);
        let rest = away.map_or(REST, |away| away.clamp(REST, LONGEST_REST));
        let rested = self.busy.map(|busy| busy + rest);
        rested.max(self.stopped_at.zip(away).map(|(at, away)| at + away))
    }
}

/// As long as this is there, nobody else writes.
#[must_use = "the turn is over when this is dropped"]
pub(crate) struct Turn {
    quiet: Arc<Mutex<Quiet>>,
    is_users: bool,
    _held: OwnedMutexGuard<()>,
}

impl Drop for Turn {
    fn drop(&mut self) {
        // The turn itself goes after this, so the next one in the background can't lose its own.
        let mut quiet = lock(&self.quiet);
        if self.is_users {
            quiet.busy = Some(Instant::now());
        } else {
            quiet.stop = None;
        }
    }
}

/// Somebody waits. Dropped when they have their turn or wait no more.
struct Wanted<'a>(&'a Mutex<Quiet>);

impl<'a> Wanted<'a> {
    fn new(quiet: &'a Mutex<Quiet>) -> Self {
        let mut known = lock(quiet);
        known.wanted += 1;
        known.busy = Some(Instant::now());
        if let Some(stop) = &known.stop {
            stop.cancel();
        }
        drop(known);
        Self(quiet)
    }
}

impl Drop for Wanted<'_> {
    fn drop(&mut self) {
        lock(self.0).wanted -= 1;
    }
}

impl Turns {
    /// For what the user asked for: waits for all that they asked for before. What has the turn in the background is stopped. It may be dropped at any time.
    pub(crate) async fn take(&self) -> Turn {
        let _wanted = Wanted::new(&self.quiet);
        let held = Arc::clone(&self.writes).lock_owned().await;
        Turn { quiet: Arc::clone(&self.quiet), is_users: true, _held: held }
    }

    /// For what runs in the background: none if somebody has the turn or waits for it. `stop` is cancelled as soon as somebody wants it, and then the turn
    /// has to be given back soon.
    pub(crate) fn take_quietly(&self, stop: &CancellationToken) -> Option<Turn> {
        let held = Arc::clone(&self.writes).try_lock_owned().ok()?;
        // Whoever came between these two lines has counted itself, and whoever comes after the next ones finds `stop`.
        let mut quiet = lock(&self.quiet);
        if quiet.wanted > 0 {
            return None;
        }
        quiet.stop = Some(stop.clone());
        drop(quiet);
        Some(Turn { quiet: Arc::clone(&self.quiet), is_users: false, _held: held })
    }

    /// How long the background has to wait before it asks for a turn. None if it may try now.
    pub(crate) fn rest(&self) -> Option<Duration> {
        let begin = lock(&self.quiet).may_begin()?;
        Some(begin.saturating_duration_since(Instant::now())).filter(|rest| !rest.is_zero())
    }

    /// What had the turn in the background was stopped in the middle, for somebody who wanted it.
    pub(crate) fn was_stopped(&self) {
        let mut quiet = lock(&self.quiet);
        quiet.stopped += 1;
        quiet.stopped_at = Some(Instant::now());
    }

    /// The remotes were fetched, whoever asked for it. What comes next is small again.
    pub(crate) fn went_through(&self) {
        let mut quiet = lock(&self.quiet);
        (quiet.stopped, quiet.stopped_at) = (0, None);
    }

    /// As if all that the user did were long ago.
    #[cfg(test)]
    pub(crate) fn rested(&self) {
        let mut quiet = lock(&self.quiet);
        (quiet.busy, quiet.stopped_at) = (None, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Asks once whether it is there, as the runtime does.
    async fn is_ready<F: Future>(work: &mut std::pin::Pin<&mut F>) -> bool {
        std::future::poll_fn(|context| std::task::Poll::Ready(work.as_mut().poll(context).is_ready())).await
    }

    #[tokio::test]
    async fn the_background_is_stopped_and_waited_for() {
        let (turns, stop) = (Turns::default(), CancellationToken::new());
        let quiet = turns.take_quietly(&stop).unwrap();
        assert!(!stop.is_cancelled());
        let mut users = std::pin::pin!(turns.take());
        assert!(!is_ready(&mut users).await, "it has not ended yet");
        assert!(stop.is_cancelled());
        drop(quiet);
        drop(users.await);
        assert!(turns.take_quietly(&CancellationToken::new()).is_some());
    }

    #[tokio::test]
    async fn the_background_never_stands_in_the_line() {
        let (turns, stop) = (Turns::default(), CancellationToken::new());
        let first = turns.take().await;
        assert!(turns.take_quietly(&stop).is_none());
        let mut second = std::pin::pin!(turns.take());
        assert!(!is_ready(&mut second).await);
        drop(first);
        // The turn belongs to the second one already, though it has not heard of it.
        assert!(turns.take_quietly(&stop).is_none());
        drop(second.await);
        assert!(!stop.is_cancelled(), "what never began is not stopped");
    }

    #[tokio::test]
    async fn who_waits_no_more_keeps_nobody_away() {
        let turns = Turns::default();
        let first = turns.take().await;
        {
            let mut given_up = std::pin::pin!(turns.take());
            assert!(!is_ready(&mut given_up).await);
        }
        drop(first);
        assert!(turns.take_quietly(&CancellationToken::new()).is_some());
    }

    #[tokio::test]
    async fn what_has_ended_is_not_stopped_any_more() {
        let (turns, stop) = (Turns::default(), CancellationToken::new());
        drop(turns.take_quietly(&stop));
        drop(turns.take().await);
        assert!(!stop.is_cancelled());
    }

    /// The user does one thing after the other, with pauses that are shorter than a large fetch.
    #[tokio::test(start_paused = true)]
    async fn the_background_comes_less_often_each_time_it_was_stopped() {
        let turns = Turns::default();
        assert_eq!(turns.rest(), None, "nobody has done anything yet");
        let mut waited = Vec::new();
        for _ in 0..6 {
            let quiet = turns.take_quietly(&CancellationToken::new()).unwrap();
            drop(quiet);
            turns.was_stopped();
            let rest = turns.rest().unwrap();
            waited.push(rest.as_secs() / 60);
            tokio::time::advance(rest).await;
            assert_eq!(turns.rest(), None);
        }
        assert_eq!(waited, [1, 5, 15, 60, 60, 60]);
        turns.was_stopped();
        turns.went_through();
        assert_eq!(turns.rest(), None);
        turns.was_stopped();
        assert_eq!(turns.rest(), Some(AWAY[0]), "it begins anew");
    }

    #[tokio::test(start_paused = true)]
    async fn the_background_waits_until_the_user_rests() {
        let minutes = Duration::from_mins;
        let turns = Turns::default();
        let turn = turns.take().await;
        tokio::time::advance(minutes(10)).await;
        drop(turn);
        assert_eq!(turns.rest(), Some(REST), "it counts from the end of what they did");
        tokio::time::advance(REST / 2).await;
        drop(turns.take().await);
        assert_eq!(turns.rest(), Some(REST));
        // After the third time a minute is not enough any more, but nobody has to be away for an hour.
        for _ in 0..4 {
            turns.was_stopped();
        }
        tokio::time::advance(minutes(50)).await;
        drop(turns.take().await);
        assert_eq!(turns.rest(), Some(LONGEST_REST));
        tokio::time::advance(LONGEST_REST).await;
        assert_eq!(turns.rest(), None);
    }

    /// Whoever had the turn fell. The next one gets it, and the background is not taken for running for ever.
    #[tokio::test]
    async fn a_turn_comes_back_from_one_who_fell() {
        let turns = Turns::default();
        let fell = tokio::spawn({
            let turns = turns.clone();
            async move {
                let _turn = turns.take().await;
                panic!("as a mistake in the work would");
            }
        });
        assert!(fell.await.unwrap_err().is_panic());
        let stop = CancellationToken::new();
        let fell = tokio::spawn({
            let (turns, stop) = (turns.clone(), stop.clone());
            async move {
                let _turn = turns.take_quietly(&stop).unwrap();
                panic!("as a mistake in the work would");
            }
        });
        assert!(fell.await.unwrap_err().is_panic());
        drop(turns.take().await);
        assert!(!stop.is_cancelled() && turns.take_quietly(&stop).is_some());
    }
}
