//! Checks that were started again. For a moment the service tells of the old run only, or of none: GitHub leaves the new one out for about a second, and
//! whoever asked then would show that everything passed and never ask again. So each stands there as running until the service tells of its new run.

use std::{collections::HashSet, time::Duration};

use asya_for_git_model::{Check, CheckState, ObjectId};
use tokio::time::Instant;

/// Longer than this the service is not corrected.
const LATE: Duration = Duration::from_secs(20);

/// One that was started again.
struct Rerun {
    commit: ObjectId,
    check: Check,
    /// The runs that were known then. One with another key is the new one.
    known: HashSet<String>,
    at: Instant,
}

/// Those of a repository.
#[derive(Default)]
pub(crate) struct Reruns {
    /// The commit that was asked about last, and its runs.
    last: Option<(ObjectId, HashSet<String>)>,
    begun: Vec<Rerun>,
}

impl Reruns {
    /// The service agreed to run it again.
    pub(crate) fn begins(&mut self, check: &Check, now: Instant) {
        // Nobody can choose a check of a commit that was not asked about.
        if let Some((commit, known)) = self.last.clone() {
            self.begun.retain(|rerun| rerun.check.key != check.key);
            let check = Check { state: CheckState::Running, summary: String::new(), seconds: None, steps: Vec::new(), ..check.clone() };
            self.begun.push(Rerun { commit, check, known, at: now });
        }
    }

    /// Puts right what the service told about the checks of a commit.
    pub(crate) fn correct(&mut self, commit: &ObjectId, all: &mut Vec<Check>, now: Instant) {
        self.last = Some((commit.clone(), all.iter().map(|check| check.key.clone()).collect()));
        self.begun.retain(|rerun| {
            if now.saturating_duration_since(rerun.at) >= LATE {
                return false;
            }
            if rerun.commit != *commit {
                return true;
            }
            let is_same = |check: &&Check| check.name == rerun.check.name && check.group == rerun.check.group;
            !all.iter().filter(is_same).any(|check| !rerun.known.contains(&check.key))
        });
        for rerun in self.begun.iter().filter(|rerun| rerun.commit == *commit) {
            match all.iter_mut().find(|check| check.key == rerun.check.key) {
                // Some services keep the key. As soon as it runs there, their word counts.
                Some(check) if check.state == CheckState::Running => {}
                Some(check) => *check = rerun.check.clone(),
                None => all.push(rerun.check.clone()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commit(letter: &str) -> ObjectId {
        ObjectId::parse(&letter.repeat(40)).unwrap()
    }

    fn check(key: &str, name: &str, state: CheckState) -> Check {
        Check {
            key: key.into(),
            name: name.into(),
            group: Some("CI".into()),
            state,
            summary: String::new(),
            seconds: Some(3),
            page: None,
            steps: Vec::new(),
            can_run_again: true,
        }
    }

    fn told(reruns: &mut Reruns, all: &[Check], now: Instant) -> Vec<(String, CheckState)> {
        let mut all = all.to_vec();
        reruns.correct(&commit("a"), &mut all, now);
        all.into_iter().map(|check| (check.key, check.state)).collect()
    }

    fn is(key: &str, state: CheckState) -> (String, CheckState) {
        (key.to_owned(), state)
    }

    #[test]
    fn it_runs_until_the_new_run_is_told() {
        use CheckState::{Failed, Passed, Running};
        // The same job for a push and for a pull request.
        let (failed, passed) = (check("1", "lamp", Failed), check("2", "lamp", Passed));
        let (mut reruns, now) = (Reruns::default(), Instant::now());
        told(&mut reruns, &[failed.clone(), passed.clone()], now);
        reruns.begins(&failed, now);
        assert_eq!(told(&mut reruns, std::slice::from_ref(&passed), now), [is("2", Passed), is("1", Running)], "left out");
        assert_eq!(told(&mut reruns, &[failed.clone(), passed.clone()], now), [is("1", Running), is("2", Passed)], "still the old one");
        assert_eq!(
            told(&mut reruns, &[check("3", "lamp", Failed), passed.clone()], now),
            [is("3", Failed), is("2", Passed)],
            "the new one"
        );
        assert_eq!(told(&mut reruns, std::slice::from_ref(&passed), now), [is("2", Passed)], "and that is the end of it");
    }

    #[test]
    fn after_a_while_the_service_is_right() {
        let failed = check("1", "lamp", CheckState::Failed);
        let (mut reruns, now) = (Reruns::default(), Instant::now());
        told(&mut reruns, std::slice::from_ref(&failed), now);
        reruns.begins(&failed, now);
        assert_eq!(told(&mut reruns, std::slice::from_ref(&failed), now + LATE), [is("1", CheckState::Failed)]);
    }

    #[test]
    fn another_commit_has_nothing_to_do_with_it() {
        let failed = check("1", "lamp", CheckState::Failed);
        let (mut reruns, now) = (Reruns::default(), Instant::now());
        told(&mut reruns, std::slice::from_ref(&failed), now);
        reruns.begins(&failed, now);
        let mut other = Vec::new();
        reruns.correct(&commit("b"), &mut other, now);
        assert!(other.is_empty());
        assert_eq!(told(&mut reruns, &[], now), [is("1", CheckState::Running)]);
    }
}
