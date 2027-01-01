//! When a changed document is written: a moment after the last change, soon enough while changes go on, and again later when it did not work.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use crate::notice::Trouble;

/// How long things wait.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Pace {
    /// Quiet after the last change.
    pub(crate) quiet: Duration,
    /// At most this long after the first one: what a crash can cost.
    pub(crate) most: Duration,
    /// Before the first new try.
    pub(crate) again: Duration,
    /// Each further one waits twice as long, up to this.
    pub(crate) again_most: Duration,
    /// Between two looks at a file that is not to be written now.
    pub(crate) held: Duration,
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            quiet: Duration::from_millis(300),
            most: Duration::from_secs(2),
            again: Duration::from_secs(5),
            again_most: Duration::from_secs(300),
            held: Duration::from_secs(60),
        }
    }
}

/// A document in memory and when it is to be written.
#[allow(clippy::struct_excessive_bools, reason = "each is a fact of its own")]
pub(crate) struct Tray<T> {
    paper: Arc<T>,
    /// The first and the last change that is not written yet.
    changed: Option<(Instant, Instant)>,
    /// When it is tried again after a failure, and how long that waited.
    again: Option<(Instant, Duration)>,
    /// It is not to be written, so that no time comes for it.
    is_held: bool,
    /// Whether something was changed since the start.
    is_touched: bool,
    /// The file is held.
    is_closed: bool,
    /// Something was noted while the file was held.
    is_noted: bool,
}

impl<T: Clone + PartialEq> Tray<T> {
    pub(crate) fn new(paper: T, is_due: bool, now: Instant) -> Self {
        Self {
            paper: Arc::new(paper),
            changed: is_due.then_some((now, now)),
            again: None,
            is_held: false,
            is_touched: false,
            is_closed: false,
            is_noted: false,
        }
    }

    /// The file is held from the start.
    pub(crate) fn close(&mut self) {
        self.is_closed = true;
    }

    pub(crate) fn paper(&self) -> Arc<T> {
        Arc::clone(&self.paper)
    }

    /// Lets `change` work on it. If it panics, nothing is changed.
    pub(crate) fn change<R>(&mut self, now: Instant, change: impl FnOnce(&mut T) -> R) -> R {
        let mut paper = (*self.paper).clone();
        let result = change(&mut paper);
        if paper != *self.paper {
            self.paper = Arc::new(paper);
            self.is_touched = true;
            self.changed = Some((self.changed.map_or(now, |(first, _)| first), now));
        }
        result
    }

    /// As [`Tray::change`], for what the user knows nothing of. As long as the file is held it makes nothing unsaved and is no reason to keep what
    /// comes to stand in the file away.
    pub(crate) fn note<R>(&mut self, now: Instant, change: impl FnOnce(&mut T) -> R) -> R {
        let (changed, is_touched) = (self.changed, self.is_touched);
        let result = self.change(now, change);
        self.is_touched = is_touched;
        if self.is_closed {
            self.is_noted |= self.changed != changed;
            self.changed = changed;
        }
        result
    }

    /// Takes what came to stand in the file, unless something was changed here. Says whether it did.
    pub(crate) fn replace(&mut self, paper: T) -> bool {
        if !self.is_touched {
            self.paper = Arc::new(paper);
            self.is_noted = false;
        }
        !self.is_touched
    }

    /// The file can be written again, and what waited for it has its time now.
    pub(crate) fn free(&mut self) {
        self.is_held = false;
        self.is_closed = false;
        self.again = None;
        if std::mem::take(&mut self.is_noted) {
            let now = Instant::now();
            self.changed.get_or_insert((now, now));
        }
    }

    /// When it is to be written. None: there is nothing to write, or no way to.
    pub(crate) fn due(&self, pace: &Pace) -> Option<Instant> {
        let (first, last) = self.changed.filter(|_| !self.is_held)?;
        let due = (last + pace.quiet).min(first + pace.most);
        Some(self.again.map_or(due, |(again, _)| again.max(due)))
    }

    /// Hands it out for writing. What is changed from now on is another write.
    pub(crate) fn take(&mut self) -> Option<Arc<T>> {
        self.changed.take().map(|_| self.paper())
    }

    /// What became of the write.
    pub(crate) fn done(&mut self, result: &Result<(), Trouble>, now: Instant, pace: &Pace) {
        match result {
            Ok(()) => self.free(),
            Err(trouble) => {
                self.is_held = matches!(trouble, Trouble::Held(_));
                self.changed.get_or_insert((now, now));
                let wait = self.again.map_or(pace.again, |(_, wait)| (wait * 2).min(pace.again_most));
                self.again = Some((now + wait, wait));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::notice::Held;

    const PACE: Pace = Pace {
        quiet: Duration::from_millis(300),
        most: Duration::from_secs(2),
        again: Duration::from_secs(5),
        again_most: Duration::from_secs(15),
        held: Duration::from_secs(60),
    };

    fn ms(number: u64) -> Duration {
        Duration::from_millis(number)
    }

    #[test]
    fn it_waits_for_quiet_but_not_forever() {
        let start = Instant::now();
        let mut tray = Tray::new(0, false, start);
        assert_eq!(tray.due(&PACE), None);
        tray.change(start, |number| *number = 1);
        assert_eq!(tray.due(&PACE), Some(start + ms(300)));
        tray.change(start + ms(200), |number| *number = 2);
        assert_eq!(tray.due(&PACE), Some(start + ms(500)));
        tray.change(start + ms(1_900), |number| *number = 3);
        assert_eq!(tray.due(&PACE), Some(start + ms(2_000)));
        assert_eq!(tray.take().as_deref(), Some(&3));
        assert_eq!((tray.take(), tray.due(&PACE)), (None, None));
    }

    #[test]
    fn a_change_to_the_same_is_none() {
        let mut tray = Tray::new(1, false, Instant::now());
        assert_eq!(tray.change(Instant::now(), |number| std::mem::replace(number, 1)), 1);
        assert_eq!(tray.due(&PACE), None);
    }

    #[test]
    fn after_a_failure_it_waits_longer_each_time() {
        let start = Instant::now();
        let mut tray = Tray::new(0, true, start);
        for wait in [5, 10, 15, 15] {
            assert!(tray.take().is_some());
            tray.done(&Err(Trouble::DiskFull), start, &PACE);
            assert_eq!(tray.due(&PACE), Some(start + Duration::from_secs(wait)));
            tray.change(start, |number| *number += 1);
            assert_eq!(tray.due(&PACE), Some(start + Duration::from_secs(wait)), "typing on does not hurry it");
        }
        tray.take();
        tray.done(&Ok(()), start, &PACE);
        assert_eq!(tray.due(&PACE), None);
        tray.change(start, |number| *number += 1);
        assert_eq!(tray.due(&PACE), Some(start + ms(300)));
    }

    #[test]
    fn what_is_held_is_not_tried_again() {
        let start = Instant::now();
        let mut tray = Tray::new(0, true, start);
        tray.take();
        tray.done(&Err(Held::Newer.into()), start, &PACE);
        assert_eq!(tray.due(&PACE), None);
        assert!(tray.take().is_some(), "but it is known to be unsaved");
        tray.done(&Err(Held::InUse.into()), start, &PACE);
        tray.free();
        assert_eq!(tray.due(&PACE), Some(start + ms(300)), "once it is free its time comes");
    }

    #[test]
    fn only_what_nobody_changed_is_replaced() {
        let mut tray = Tray::new(1, false, Instant::now());
        assert!(tray.replace(2) && *tray.paper() == 2);
        assert_eq!(tray.due(&PACE), None, "it stands in the file already");
        tray.change(Instant::now(), |number| *number = 3);
        tray.take();
        assert!(!tray.replace(4) && *tray.paper() == 3);
    }

    proptest! {
        #[test]
        fn no_change_waits_longer_than_promised(gaps in proptest::collection::vec(0_u64..1_000, 1..40)) {
            let mut now = Instant::now();
            let mut tray = Tray::new(0_usize, false, now);
            let mut first = None;
            for (number, gap) in gaps.into_iter().enumerate() {
                now += ms(gap);
                if tray.due(&PACE).is_some_and(|due| due <= now) {
                    prop_assert_eq!(tray.take().map(|taken| *taken), Some(number));
                    first = None;
                }
                tray.change(now, |value| *value = number + 1);
                let first = *first.get_or_insert(now);
                let due = tray.due(&PACE).unwrap();
                prop_assert!(due >= now && due <= first + PACE.most && due <= now + PACE.quiet);
            }
        }
    }
}
