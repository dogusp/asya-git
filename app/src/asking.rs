//! How an object of Qt asks the core. The question runs on Tokio's threads, and the answer comes back on Qt's.
//!
//! ```text
//! // In the object: asking: Asking
//! let thread = self.qt_thread();
//! self.as_mut().rust_mut().asking.ask(thread, core.history(id), |object, answer| object.show(answer));
//! ```

use std::{
    future::Future,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use cxx_qt::{CxxQtThread, Threading};
use tokio::task::AbortHandle;
use tokio_util::sync::CancellationToken;

use crate::{desk, running};

/// One line of questions, of which only the last counts: the next one stops the one before, whose answer never arrives. It is for reading, which may
/// be cut off anywhere, also by the end of the app. What changes something goes through [`work`].
#[derive(Debug, Default)]
pub struct Asking {
    current: Arc<AtomicU64>,
    task: Option<AbortHandle>,
}

/// The number of a question.
struct Turn {
    current: Arc<AtomicU64>,
    number: u64,
}

impl Turn {
    /// Whether no other question came after it.
    fn is_current(&self) -> bool {
        self.current.load(Ordering::Acquire) == self.number
    }
}

impl Asking {
    /// Asks `question`; `take` gets the answer on Qt's thread, unless another was asked meanwhile or the object is gone.
    pub fn ask<T, A>(
        &mut self,
        thread: CxxQtThread<T>,
        question: impl Future<Output = A> + Send + 'static,
        take: impl FnOnce(Pin<&mut T>, A) + Send + 'static,
    ) where
        T: Threading + 'static,
        A: Send + 'static,
    {
        let turn = self.next();
        self.task = desk::spawn(async move {
            let answer = question.await;
            // The object may be gone; then nobody wants the answer.
            let _ = thread.queue(move |object| {
                if turn.is_current() {
                    take(object, answer);
                }
            });
        });
    }

    /// Stops the question that is out. Its answer does not arrive.
    pub fn forget(&mut self) {
        self.next();
    }

    fn next(&mut self) -> Turn {
        if let Some(task) = self.task.take() {
            task.abort();
        }
        let number = self.current.fetch_add(1, Ordering::AcqRel) + 1;
        Turn { current: Arc::clone(&self.current), number }
    }
}

impl Drop for Asking {
    fn drop(&mut self) {
        self.forget();
    }
}

/// Does what changes something. It goes on to its own end, whatever becomes of the object; `take` gets what came of it on Qt's thread if the object
/// is still there.
///
/// `words` say what it does, "Pushing longer-bow to origin": closing the window while it runs shows them and asks whether to wait or to stop. To stop,
/// the token that `work` gets is cancelled, and `work` ends in its own orderly way; nothing cuts it off.
pub fn work<T, A, F>(
    words: impl Into<String>,
    thread: CxxQtThread<T>,
    work: impl FnOnce(CancellationToken) -> F + Send + 'static,
    take: impl FnOnce(Pin<&mut T>, A) + Send + 'static,
) where
    T: Threading + 'static,
    A: Send + 'static,
    F: Future<Output = A> + Send + 'static,
{
    let running = running::begin(words);
    desk::spawn(async move {
        let answer = work(running.stop()).await;
        let _ = thread.queue(move |object| {
            take(object, answer);
            // Not before: the window would close over an error that nobody saw.
            drop(running);
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_last_question_counts() {
        let mut asking = Asking::default();
        let first = asking.next();
        assert!(first.is_current());
        let second = asking.next();
        assert!(!first.is_current() && second.is_current());
        asking.forget();
        assert!(!second.is_current());
        let third = asking.next();
        drop(asking);
        assert!(!third.is_current(), "an object that is gone wants nothing");
    }

    #[tokio::test]
    async fn the_question_before_is_stopped() {
        let mut asking = Asking::default();
        let task = tokio::spawn(std::future::pending::<()>());
        asking.task = Some(task.abort_handle());
        asking.next();
        assert!(task.await.unwrap_err().is_cancelled());
    }
}
