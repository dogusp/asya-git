//! The rules of the branch that is checked out, as its service tells them, for the warning in the commit box and the question before a forced push.
//!
//! They are kept for a while, as they are asked for whenever anything of the service may be new. What failed is never kept, so it is asked again with the next
//! news: when the network is back, after a sign-in, after a fetch. Nothing here is the last word, as only the service knows what it will take.

use std::time::Duration;

use asya_for_git_model::{AccountId, BranchName, Failure, FailureKind, RemoteAddress, Rules};
use tokio::time::{Instant, timeout};

use crate::{Event, Part, Repo, lock, services::name_at_remote};

/// So long the service is not asked for them again. They change seldom, and a push that is refused ends it at once.
const FRESH: Duration = Duration::from_mins(5);
/// So long they count while nobody answers. After that it is better to say nothing than what may be wrong.
const COUNTS: Duration = Duration::from_hours(1);
/// The question before a forced push waits for them no longer than this.
const WAITED_FOR: Duration = Duration::from_secs(3);

/// What they are the rules of. Another account can have others for the same branch.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Of {
    address: RemoteAddress,
    account: AccountId,
    branch: BranchName,
}

/// The rules that were told last, and how often a push was refused for one. An answer that was on its way then may be from before the rule.
#[derive(Default)]
pub(crate) struct Known {
    told: Option<Told>,
    refused: u64,
}

impl Known {
    /// Keeps an answer that was asked for when `refused` was this. True if it is another one than before.
    fn keep(&mut self, mut told: Told, refused: u64) -> bool {
        told.is_doubtful = self.refused != refused;
        let is_new =
            self.told.as_ref().is_none_or(|before| before.of != told.of || before.rules != told.rules || !before.counts(told.asked));
        self.told = Some(told);
        is_new
    }

    /// The account they were asked with is signed out.
    pub(crate) fn forget(&mut self) {
        self.told = None;
    }

    fn refused(&mut self) {
        self.refused += 1;
        if let Some(told) = &mut self.told {
            told.is_doubtful = true;
        }
    }
}

struct Told {
    of: Of,
    rules: Rules,
    asked: Instant,
    /// A push was refused since.
    is_doubtful: bool,
}

impl Told {
    fn is_fresh(&self, now: Instant) -> bool {
        !self.is_doubtful && now.saturating_duration_since(self.asked) < FRESH
    }

    fn counts(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.asked) < COUNTS
    }
}

impl Repo {
    /// What the branch that is checked out is called at the remote: the service knows only that name. Its own name if it was never sent there, and none without a
    /// branch.
    #[must_use]
    pub fn branch_at_remote(&self) -> Option<BranchName> {
        name_at_remote(self.status()?.as_ref(), self.remote().map(|remote| remote.name).as_ref())
    }

    fn ruled(&self, name: Option<BranchName>) -> Result<Of, Failure> {
        let missing = || Failure::new(FailureKind::NotFound);
        let address = self.remote().and_then(|remote| remote.fetch).ok_or_else(missing)?;
        let host = address.host().unwrap_or_default().to_owned();
        let account = self.account().ok_or_else(|| Failure::new(FailureKind::SignIn(host)))?;
        Ok(Of { address, account, branch: name.ok_or_else(missing)? })
    }

    /// What the branch that is checked out asks at its remote of those who push to it. It may be called for every [`Part::Service`]: the service is asked only if
    /// what it told is no longer fresh. With [`Rules::is_partial`] nothing in it says that something is allowed. If they are others than before,
    /// [`Part::Service`] is told.
    ///
    /// # Errors
    /// As in [`Repo::at_service`]; `NotFound` without a branch. What was known before is still known then.
    pub async fn rules(&self) -> Result<Rules, Failure> {
        // One after the other, so that the second hears what the first was told.
        let _one = self.0.asking_rules.lock().await;
        let of = self.ruled(self.branch_at_remote())?;
        let refused = {
            let known = lock(&self.0.rules);
            if let Some(told) = known.told.as_ref().filter(|told| told.of == of && told.is_fresh(Instant::now())) {
                return Ok(told.rules.clone());
            }
            known.refused
        };
        let asked = Instant::now();
        let rules = self.rules_at_service(&of.branch).await?;
        // The remote or the account can be another one by now. Then this is no answer about the new one.
        if !self.ruled(Some(of.branch.clone())).is_ok_and(|now| now == of) {
            return Ok(rules);
        }
        let told = Told { of, rules: rules.clone(), asked, is_doubtful: false };
        let is_new = lock(&self.0.rules).keep(told, refused);
        if is_new {
            self.tell(Event::Changed(self.0.id, Part::Service));
        }
        Ok(rules)
    }

    /// The same from memory: nobody is asked. None if they were never told for this branch and account, or too long ago.
    #[must_use]
    pub fn known_rules(&self) -> Option<Rules> {
        let of = self.ruled(self.branch_at_remote()).ok()?;
        lock(&self.0.rules).told.as_ref().filter(|told| told.of == of && told.counts(Instant::now())).map(|told| told.rules.clone())
    }

    /// For a question that the user waits for.
    pub(crate) async fn rules_soon(&self) -> Option<Rules> {
        match timeout(WAITED_FOR, self.rules()).await {
            Ok(Ok(rules)) => Some(rules),
            _ => self.known_rules(),
        }
    }

    /// The service refused a push for a rule, so there may be one that nobody knew.
    pub(crate) fn rules_may_be_new(&self) {
        lock(&self.0.rules).refused();
        self.ask_service_soon();
    }
}

#[cfg(test)]
mod tests {
    use asya_for_git_model::{Host, ServiceKind};

    use super::*;

    fn told(asked: Instant) -> Told {
        let of = Of {
            address: RemoteAddress::parse("https://github.com/harbour/lamp").unwrap(),
            account: AccountId { service: ServiceKind::GitHub, host: Host::parse("github.com").unwrap(), user: "7".into() },
            branch: BranchName::new("main").unwrap(),
        };
        Told { of, rules: Rules::default(), asked, is_doubtful: false }
    }

    /// The service answered before the rule was there, and the push that met it was quicker than the answer.
    #[test]
    fn an_answer_from_before_a_refusal_is_not_fresh() {
        let now = Instant::now();
        let mut known = Known::default();
        let is_fresh = |known: &Known| known.told.as_ref().is_some_and(|told| told.is_fresh(now));
        let before = known.refused;
        known.refused();
        assert!(known.keep(told(now), before));
        assert!(!is_fresh(&known), "it is known, and asked for again");
        assert!(!known.keep(told(now), known.refused) && is_fresh(&known));
        known.refused();
        assert!(!is_fresh(&known));
    }

    #[test]
    fn they_are_fresh_for_a_while_and_count_for_longer() {
        let asked = Instant::now();
        let mut told = told(asked);
        let second = Duration::from_secs(1);
        assert!(told.is_fresh(asked) && told.is_fresh(asked + FRESH - second) && !told.is_fresh(asked + FRESH));
        assert!(told.counts(asked + COUNTS - second) && !told.counts(asked + COUNTS));
        told.is_doubtful = true;
        assert!(!told.is_fresh(asked) && told.counts(asked), "it is asked again, and until then it is what is known");
    }
}
