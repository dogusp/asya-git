//! The end of the app. The window is gone; what must not be lost is waited for, but not for ever.
//!
//! What writes ended before: the window does not close over it (`running`). Only when the system ends the session can something be left, and that is told
//! to stop and waited for here. Whoever else has something to do at the end says so with [`before_end`], as `auth` with its `Accounts::settle()`.
//! The settings and the state are written after all of it, as it may still change something. What only reads is cut off.

use std::{
    future::Future,
    pin::Pin,
    sync::{Mutex, PoisonError},
    time::Duration,
};

use tokio::time::{Instant, timeout, timeout_at};

use crate::{desk, running};

/// How long all of it together may take.
const LIMIT: Duration = Duration::from_secs(10);
/// How long the disk may take for two small files.
const DISK_LIMIT: Duration = Duration::from_secs(5);
/// How long threads may take that wait for the disk.
pub(crate) const THREADS_LIMIT: Duration = Duration::from_secs(1);
/// Windows calls a program that answers later than after five seconds one that hangs.
const SESSION_LIMIT: Duration = Duration::from_secs(4);

type Work = Pin<Box<dyn Future<Output = ()> + Send>>;
type Start = Box<dyn FnOnce() -> Work + Send>;

/// What is waited for.
#[derive(Default)]
struct Ending(Vec<(&'static str, Start)>);

static ENDING: Mutex<Ending> = Mutex::new(Ending(Vec::new()));

/// `work` is started when the app ends, and waited for up to a limit. `name` is for the log.
pub fn before_end<F>(name: &'static str, work: impl FnOnce() -> F + Send + 'static)
where
    F: Future<Output = ()> + Send + 'static,
{
    ENDING.lock().unwrap_or_else(PoisonError::into_inner).add(name, work);
}

/// Waits for all of it, and then for the files of the store.
pub(crate) async fn finish() {
    let ending = std::mem::take(&mut *ENDING.lock().unwrap_or_else(PoisonError::into_inner));
    running::stop_for_the_end();
    let (writes, late) = tokio::join!(timeout(LIMIT, running::all_ended()), ending.finish(LIMIT));
    if writes.is_err() {
        tracing::error!("something that writes did not stop in time");
    }
    for name in late {
        tracing::warn!(name, "ended without waiting any longer");
    }
    let Some(store) = desk::store() else { return };
    match timeout(DISK_LIMIT, store.settle()).await {
        Ok(Ok(())) => {}
        Ok(Err(_)) => tracing::error!("not all settings could be written"),
        Err(_) => tracing::error!("the disk did not answer in time"),
    }
}

/// The system asks whether its session may end, and may end this program right after. It is asked on Qt's thread, and the answer is the return from
/// here, so this waits. The app may go on afterwards: another program can refuse.
pub(crate) fn session_ends() {
    let Some(store) = desk::store() else { return };
    match desk::wait_for(async { timeout(SESSION_LIMIT, store.settle()).await }) {
        Some(Ok(Ok(()))) | None => {}
        Some(Ok(Err(_)) | Err(_)) => tracing::error!("not all settings could be written before the session ended"),
    }
}

impl Ending {
    fn add<F>(&mut self, name: &'static str, work: impl FnOnce() -> F + Send + 'static)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        self.0.push((name, Box::new(move || Box::pin(work()))));
    }

    /// The names of those that took longer than `limit` or failed. All run at the same time.
    async fn finish(self, limit: Duration) -> Vec<&'static str> {
        let end = Instant::now() + limit;
        let running: Vec<_> = self.0.into_iter().map(|(name, start)| (name, tokio::spawn(start()))).collect();
        let mut late = Vec::new();
        for (name, task) in running {
            let stop = task.abort_handle();
            if !matches!(timeout_at(end, task).await, Ok(Ok(()))) {
                stop.abort();
                late.push(name);
            }
        }
        late
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    use super::*;

    #[tokio::test]
    async fn all_is_waited_for_but_not_for_ever() {
        let is_done = Arc::new(AtomicBool::new(false));
        let mut ending = Ending::default();
        ending.add("never", std::future::pending::<()>);
        let done = Arc::clone(&is_done);
        ending.add("soon", move || async move {
            tokio::time::sleep(Duration::from_millis(20)).await;
            done.store(true, Ordering::SeqCst);
        });
        assert_eq!(ending.finish(Duration::from_millis(300)).await, ["never"]);
        assert!(is_done.load(Ordering::SeqCst), "one that hangs does not take the time of the others");
    }

    #[test]
    fn another_start_has_the_patience_for_the_longest_end() {
        assert!(LIMIT + DISK_LIMIT + THREADS_LIMIT < asya_for_git_system::single::TRYING);
    }

    #[tokio::test]
    async fn one_that_fails_stops_nothing() {
        let mut ending = Ending::default();
        ending.add("broken", || async { panic!("on purpose") });
        ending.add("whole", || async {});
        assert_eq!(ending.finish(Duration::from_secs(5)).await, ["broken"]);
    }
}
