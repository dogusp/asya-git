//! One thing after the other for each key, in the order it was asked for.
//!
//! The system may ask the user something first, and whoever called may stop waiting for that. A call to the system can't be taken back: a token
//! whose writing nobody waits for any more is still written once the user answers. So everything about one key stands in a line, and what was
//! asked for last has the last word: a token that was deleted stays deleted.

use std::{
    collections::HashMap,
    fmt,
    panic::AssertUnwindSafe,
    sync::{Mutex, PoisonError},
};

use futures_util::future::{BoxFuture, FutureExt as _};
use tokio::{
    runtime::Handle,
    sync::{mpsc, oneshot},
};

use super::SecretStoreError;

type Job = BoxFuture<'static, ()>;

/// What becomes of work that did not begin before its caller left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Left {
    /// It is not done: nobody is there for its result, and the caller was told that it failed.
    Dropped,
    /// It is done all the same.
    Done,
}

#[derive(Default)]
pub(super) struct Lines(Mutex<HashMap<String, mpsc::UnboundedSender<Job>>>);

impl fmt::Debug for Lines {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Lines")
    }
}

impl Lines {
    /// Puts `work` at the end of the line of `key` at once, not when the answer is first waited for. Has to be called inside of a Tokio runtime.
    pub(super) fn ask<'a, T: Send + 'static>(
        &self,
        key: &str,
        left: Left,
        work: impl Future<Output = Result<T, SecretStoreError>> + Send + 'static,
    ) -> BoxFuture<'a, Result<T, SecretStoreError>> {
        let (answer, answered) = oneshot::channel();
        let job = async move {
            if left == Left::Done || !answer.is_closed() {
                // The caller may have left while it was done.
                let _ = answer.send(work.await);
            }
        };
        let queued = self.queue(key, job.boxed());
        async move {
            queued?;
            answered.await.unwrap_or_else(|_| Err(SecretStoreError::Other("the call to the system broke off".to_owned())))
        }
        .boxed()
    }

    fn queue(&self, key: &str, job: Job) -> Result<(), SecretStoreError> {
        let runtime = Handle::try_current().map_err(|error| SecretStoreError::Other(error.to_string()))?;
        let mut lines = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let job = match lines.get(key) {
            // It comes back when the runtime that worked on this line has ended.
            Some(line) => match line.send(job) {
                Ok(()) => return Ok(()),
                Err(back) => back.0,
            },
            None => job,
        };
        let (line, mut jobs) = mpsc::unbounded_channel::<Job>();
        // When the store is dropped, what stands in the line is still done.
        runtime.spawn(async move {
            while let Some(job) = jobs.recv().await {
                // One that breaks off must not take those behind it along. Its caller learns of it, as its end of the answer is gone.
                let _ = AssertUnwindSafe(job).catch_unwind().await;
            }
        });
        // It can't fail: the other end is in the task above.
        let _ = line.send(job);
        lines.insert(key.to_owned(), line);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::{sync::Arc, time::Duration};

    use tokio::sync::Notify;

    use super::*;

    /// A store whose writing waits for an answer of the user, as the keychain's does.
    #[derive(Default)]
    struct Slow {
        lines: Lines,
        kept: Arc<Mutex<Vec<&'static str>>>,
        asks: Arc<Notify>,
        answer: Arc<Notify>,
    }

    impl Slow {
        fn write(&self, key: &str, value: &'static str) -> BoxFuture<'static, Result<(), SecretStoreError>> {
            let (kept, asks, answer) = (Arc::clone(&self.kept), Arc::clone(&self.asks), Arc::clone(&self.answer));
            self.lines.ask(key, Left::Dropped, async move {
                asks.notify_one();
                answer.notified().await;
                kept.lock().unwrap().push(value);
                Ok(())
            })
        }

        fn delete(&self, key: &str) -> BoxFuture<'static, Result<(), SecretStoreError>> {
            let kept = Arc::clone(&self.kept);
            self.lines.ask(key, Left::Done, async move {
                kept.lock().unwrap().clear();
                Ok(())
            })
        }

        fn read(&self, key: &str) -> BoxFuture<'static, Result<Vec<&'static str>, SecretStoreError>> {
            let kept = Arc::clone(&self.kept);
            self.lines.ask(key, Left::Dropped, async move { Ok(kept.lock().unwrap().clone()) })
        }
    }

    const SHORT: Duration = Duration::from_millis(20);

    #[tokio::test]
    async fn a_delete_wins_over_a_write_that_nobody_waits_for_any_more() {
        let store = Slow::default();
        assert!(tokio::time::timeout(SHORT, store.write("a", "token")).await.is_err());
        // The question is still on the screen, and signing out does not wait for its answer for ever, either.
        assert!(tokio::time::timeout(SHORT, store.delete("a")).await.is_err());
        store.answer.notify_one();
        assert_eq!(store.read("a").await, Ok(vec![]));
    }

    #[tokio::test]
    async fn a_write_after_a_delete_stays() {
        let store = Slow::default();
        let (deleted, written) = (store.delete("a"), store.write("a", "new"));
        store.answer.notify_one();
        // The order of the calls counts, not that of the waiting.
        written.await.unwrap();
        deleted.await.unwrap();
        assert_eq!(store.read("a").await, Ok(vec!["new"]));
    }

    #[tokio::test]
    async fn a_write_that_did_not_begin_is_dropped_with_its_caller() {
        let store = Slow::default();
        let first = store.write("a", "one");
        store.asks.notified().await;
        drop(store.write("a", "two"));
        store.answer.notify_one();
        first.await.unwrap();
        assert_eq!(store.read("a").await, Ok(vec!["one"]));
    }

    #[tokio::test]
    async fn another_key_does_not_wait() {
        let store = Slow::default();
        let _asking = store.write("a", "one");
        store.asks.notified().await;
        assert_eq!(store.read("b").await, Ok(vec![]));
    }

    #[tokio::test]
    async fn work_that_breaks_off_is_told_and_the_next_is_done() {
        let lines = Lines::default();
        let broken = lines.ask::<()>("a", Left::Done, async { panic!("made up") });
        let next = lines.ask("a", Left::Done, async { Ok(1) });
        assert!(matches!(broken.await, Err(SecretStoreError::Other(_))));
        assert_eq!(next.await, Ok(1));
    }

    #[test]
    fn a_line_outlives_the_runtime_it_began_in() {
        let lines = Lines::default();
        for number in 0..2 {
            let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
            assert_eq!(runtime.block_on(async { lines.ask("a", Left::Done, async move { Ok(number) }).await }), Ok(number));
        }
        assert!(matches!(lines.ask("a", Left::Done, async { Ok(()) }).now_or_never(), Some(Err(SecretStoreError::Other(_)))));
    }
}
