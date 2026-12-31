//! What writes at the moment: a push, a commit, a rebase. The window does not close over it unasked, and nothing of it is ever cut off: it is told to
//! stop, and waited for.
//!
//! [`crate::asking::work`] does it for whatever an object of Qt asks for. What changes something without such an object calls [`begin`].

use std::sync::{Mutex, MutexGuard, PoisonError};

use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

use crate::desk::{self, News};

struct Work {
    number: u64,
    words: String,
    stop: CancellationToken,
}

struct List {
    all: Vec<Work>,
    last: u64,
    /// The app ends, and what begins now is stopped at once.
    is_ending: bool,
}

struct Works {
    list: Mutex<List>,
    /// One of them ended.
    ended: Notify,
}

static WORKS: Works = Works::new();

/// Something that writes, until this is dropped.
#[must_use = "it counts as ended when this is dropped"]
pub struct Running {
    works: &'static Works,
    number: u64,
    stop: CancellationToken,
}

/// Something begins to write. `words` say what, for a person: "Pushing longer-bow to origin".
pub fn begin(words: impl Into<String>) -> Running {
    let running = WORKS.begin(words.into());
    desk::news().tell(&News::Running);
    running
}

/// The words of all of it, the oldest first.
pub(crate) fn words() -> Vec<String> {
    WORKS.list().all.iter().map(|work| work.words.clone()).collect()
}

/// Asks all of it to stop.
pub(crate) fn stop_all() {
    WORKS.stop_all(false);
}

/// Asks all of it to stop, and what begins from now on as well.
pub(crate) fn stop_for_the_end() {
    WORKS.stop_all(true);
}

/// Waits until nothing writes.
pub(crate) async fn all_ended() {
    WORKS.all_ended().await;
}

impl Running {
    /// Says when it is to stop. Whoever does the work listens to it, and ends by itself in an orderly way.
    #[must_use]
    pub fn stop(&self) -> CancellationToken {
        self.stop.clone()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.works.list().all.retain(|work| work.number != self.number);
        self.works.ended.notify_waiters();
        desk::news().tell(&News::Running);
    }
}

impl Works {
    const fn new() -> Self {
        Self { list: Mutex::new(List { all: Vec::new(), last: 0, is_ending: false }), ended: Notify::const_new() }
    }

    fn list(&self) -> MutexGuard<'_, List> {
        self.list.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn begin(&'static self, words: String) -> Running {
        let mut list = self.list();
        list.last += 1;
        let (number, stop) = (list.last, CancellationToken::new());
        if list.is_ending {
            stop.cancel();
        }
        list.all.push(Work { number, words, stop: stop.clone() });
        Running { works: self, number, stop }
    }

    fn stop_all(&self, is_ending: bool) {
        let mut list = self.list();
        list.is_ending |= is_ending;
        let all: Vec<_> = list.all.iter().map(|work| work.stop.clone()).collect();
        // Outside of the lock: whoever hears of it may end at once.
        drop(list);
        all.iter().for_each(CancellationToken::cancel);
    }

    async fn all_ended(&self) {
        loop {
            let mut ended = std::pin::pin!(self.ended.notified());
            // Before looking, so that no end is missed.
            ended.as_mut().enable();
            if self.list().all.is_empty() {
                return;
            }
            ended.await;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        time::Duration,
    };

    use super::*;

    fn works() -> &'static Works {
        Box::leak(Box::new(Works::new()))
    }

    #[tokio::test]
    async fn it_is_told_to_stop_and_ends_by_itself() {
        let works = works();
        let running = works.begin("Pushing longer-bow".into());
        assert_eq!(works.list().all[0].words, "Pushing longer-bow");
        let is_orderly = Arc::new(AtomicBool::new(false));
        let orderly = Arc::clone(&is_orderly);
        tokio::spawn(async move {
            running.stop().cancelled().await;
            tokio::time::sleep(Duration::from_millis(20)).await;
            orderly.store(true, Ordering::SeqCst);
            drop(running);
        });
        works.stop_all(false);
        works.all_ended().await;
        assert!(is_orderly.load(Ordering::SeqCst), "nobody went on before it had ended");
    }

    #[tokio::test]
    async fn one_that_fails_has_ended_too() {
        let works = works();
        let running = works.begin("Merging".into());
        let task = tokio::spawn(async move {
            let _running = running;
            panic!("on purpose");
        });
        works.all_ended().await;
        assert!(task.await.is_err());
    }

    #[test]
    fn what_begins_at_the_end_is_stopped_at_once() {
        let works = works();
        let before = works.begin("Fetching".into());
        assert!(!before.stop().is_cancelled());
        works.stop_all(false);
        assert!(!works.begin("Committing".into()).stop().is_cancelled(), "the user went on");
        works.stop_all(true);
        assert!(before.stop().is_cancelled() && works.begin("Tagging".into()).stop().is_cancelled());
    }
}
