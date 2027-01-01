//! Telling Qt's objects what happened. Whoever has news tells a [`Hub`], from any thread; each object that listens gets it on Qt's thread, through
//! the queue of its own.

use std::{
    pin::Pin,
    sync::{Mutex, PoisonError},
};

use cxx_qt::{CxxQtThread, Threading};

type Ear<N> = Box<dyn Fn(&N) -> bool + Send>;

/// News of one kind, and who wants them.
pub struct Hub<N> {
    ears: Mutex<Vec<Ear<N>>>,
}

impl<N> Default for Hub<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<N> Hub<N> {
    /// Without listeners.
    #[must_use]
    pub const fn new() -> Self {
        Self { ears: Mutex::new(Vec::new()) }
    }

    /// `ear` hears everything from now on, on the thread of whoever tells it, until it returns false. It must not use this hub.
    pub fn hear(&self, ear: impl Fn(&N) -> bool + Send + 'static) {
        self.ears.lock().unwrap_or_else(PoisonError::into_inner).push(Box::new(ear));
    }

    /// Tells everybody.
    pub fn tell(&self, news: &N) {
        self.ears.lock().unwrap_or_else(PoisonError::into_inner).retain(|ear| ear(news));
    }
}

impl<N: Clone + Send + 'static> Hub<N> {
    /// An object of Qt hears everything from now on, on its own thread, as long as it is there. `thread` is its `qt_thread()`.
    pub fn listen<T: Threading + 'static>(&self, thread: CxxQtThread<T>, take: fn(Pin<&mut T>, N)) {
        self.hear(move |news| {
            let news = news.clone();
            thread.queue(move |object| take(object, news)).is_ok()
        });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    #[test]
    fn everybody_hears_until_they_are_gone() {
        let hub = Hub::new();
        let (one, first) = mpsc::channel();
        let (other, second) = mpsc::channel();
        hub.hear(move |news: &u8| one.send(*news).is_ok());
        hub.hear(move |news: &u8| other.send(*news).is_ok());
        hub.tell(&1);
        assert_eq!(first.recv(), Ok(1));
        drop(first);
        hub.tell(&2);
        assert_eq!(second.try_iter().collect::<Vec<_>>(), [1, 2]);
        assert_eq!(hub.ears.lock().unwrap().len(), 1, "the one that is gone is forgotten");
    }
}
