//! When to tell: a moment after the last change, or now and then while they never stop.

use std::time::{Duration, Instant};

/// Many changes in a short time become one. Knows no clock of its own.
#[derive(Debug, Clone)]
pub(crate) struct Calm {
    quiet: Duration,
    most: Duration,
    storm: Duration,
    /// How long changes may go on before they are told. Each time they did not stop by then it doubles, up to `storm`: whoever hears reads
    /// the whole repository each time.
    patience: Duration,
    /// The first and the last change that was not told.
    changed: Option<(Instant, Instant)>,
}

impl Calm {
    pub(crate) fn new(quiet: Duration, most: Duration, storm: Duration) -> Self {
        Self { quiet, most, storm, patience: most, changed: None }
    }

    /// Something changed. True if it is the first since the last time it was told.
    pub(crate) fn changed(&mut self, now: Instant) -> bool {
        let first = self.changed.map(|(first, _)| first);
        self.changed = Some((first.unwrap_or(now), now));
        first.is_none()
    }

    /// Starts to wait anew, if there is something to tell: the system may still have more to say of what just ended.
    pub(crate) fn restart(&mut self, now: Instant) {
        self.changed = self.changed.map(|_| (now, now));
    }

    /// When it is to be told.
    pub(crate) fn due(&self) -> Option<Instant> {
        self.changed.map(|(first, last)| (last + self.quiet).min(first + self.patience))
    }

    /// It is told now.
    pub(crate) fn told(&mut self, now: Instant) {
        let is_quiet = self.changed.take().is_none_or(|(_, last)| last + self.quiet <= now);
        self.patience = if is_quiet { self.most } else { (self.patience * 2).min(self.storm) };
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn ms(number: u64) -> Duration {
        Duration::from_millis(number)
    }

    fn calm() -> Calm {
        Calm::new(ms(200), ms(2_000), ms(10_000))
    }

    #[test]
    fn many_changes_are_one() {
        let start = Instant::now();
        let mut calm = calm();
        assert_eq!(calm.due(), None);
        assert!(calm.changed(start));
        assert!(!calm.changed(start + ms(150)));
        assert_eq!(calm.due(), Some(start + ms(350)));
        calm.told(start + ms(350));
        assert_eq!(calm.due(), None);
        assert!(calm.changed(start + ms(400)));
    }

    /// Changes every 100 ms for `length`; gives when it was told.
    fn storm(calm: &mut Calm, start: Instant, length: u64) -> Vec<u64> {
        let mut told = Vec::new();
        for at in (0..length).step_by(100) {
            let now = start + ms(at);
            if calm.due().is_some_and(|due| due <= now) {
                calm.told(now);
                told.push(at);
            }
            calm.changed(now);
        }
        told
    }

    #[test]
    fn a_storm_is_told_now_and_then_and_ever_more_rarely() {
        let start = Instant::now();
        let mut calm = calm();
        assert_eq!(storm(&mut calm, start, 40_000), [2_000, 6_000, 14_000, 24_000, 34_000]);
        let later = start + ms(60_000);
        assert!(calm.due().unwrap() <= later);
        calm.told(later);
        assert_eq!(storm(&mut calm, later, 3_000), [2_000], "after a quiet time it starts anew");
    }

    #[test]
    fn a_new_start_waits_for_what_is_late() {
        let start = Instant::now();
        let mut calm = calm();
        calm.restart(start);
        assert_eq!(calm.due(), None);
        calm.changed(start);
        calm.restart(start + ms(5_000));
        assert_eq!(calm.due(), Some(start + ms(5_200)));
    }

    proptest! {
        #[test]
        fn every_change_is_told_in_time(gaps in proptest::collection::vec(0_u64..500, 1..200)) {
            let mut now = Instant::now();
            let mut calm = calm();
            let mut waiting: Option<Instant> = None;
            for gap in gaps {
                let next = now + ms(gap);
                if let Some(due) = calm.due().filter(|due| *due <= next) {
                    let since = waiting.take().unwrap();
                    prop_assert!(due <= since + ms(10_000));
                    calm.told(due);
                    prop_assert_eq!(calm.due(), None);
                }
                now = next;
                calm.changed(now);
                waiting.get_or_insert(now);
                prop_assert!(calm.due().unwrap() <= now + ms(200));
            }
            prop_assert!(calm.due().is_some());
        }
    }
}
