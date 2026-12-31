//! How far something is.

/// What is being done, as Git names its own stages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Stage {
    /// Finding out what to send.
    Counting,
    /// Making it small.
    Compressing,
    /// Getting it.
    Receiving,
    /// Sending it.
    Sending,
    /// Putting it together.
    Resolving,
    /// Writing the files.
    CheckingOut,
    /// Files of Git LFS.
    LargeFiles,
    /// A hook is running.
    Hook,
    /// One commit after another.
    Replaying,
    /// Something else.
    Working,
}

/// How far it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    /// What is being done.
    pub stage: Stage,
    /// How many are done and how many there are. None if nobody knows.
    pub count: Option<(u64, u64)>,
    /// The bytes that went over the line so far.
    pub bytes: Option<u64>,
}

impl Progress {
    /// The part that is done, from 0 to 1.
    #[must_use]
    #[allow(clippy::cast_precision_loss, reason = "it is only drawn as a bar")]
    pub fn part(&self) -> Option<f64> {
        match self.count {
            Some((done, all)) if all > 0 => Some((done as f64 / all as f64).min(1.0)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_part_stays_between_nothing_and_all() {
        let part = |count| Progress { stage: Stage::Receiving, count, bytes: None }.part();
        assert_eq!(part(Some((1, 4))), Some(0.25));
        assert_eq!(part(Some((5, 4))), Some(1.0));
        assert_eq!(part(Some((0, 0))), None);
        assert_eq!(part(None), None);
    }
}
