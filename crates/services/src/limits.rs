//! How much a service lets itself be asked, read from its answers.
//!
//! | Service | Told in | Read at, 2026-12-31 |
//! | --- | --- | --- |
//! | GitHub | `x-ratelimit-remaining`, `-limit`, `-reset`; `retry-after`; 403 or 429 | docs.github.com/en/rest/using-the-rest-api/rate-limits-for-the-rest-api |
//! | GitLab | `RateLimit-Remaining`, `-Limit`, `-Reset`; `Retry-After`; 429 | `docs.gitlab.com/user/gitlab_com/rate_limits` |
//! | Bitbucket Cloud | 429; how much is left is told to other kinds of tokens only | support.atlassian.com/bitbucket-cloud/docs/api-request-limits |
//! | Data Center | 429 | confluence.atlassian.com/bitbucketserver, 976171954 |

use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use reqwest::header::{HeaderMap, RETRY_AFTER};
use tokio::time::Instant;

/// Nobody is waited for longer than this at once.
const LONGEST: Duration = Duration::from_hours(24);
/// How long to wait when nothing is said: "at least one minute", then twice as long each time (GitHub's best practices).
const UNTOLD: Duration = Duration::from_mins(1);
/// Below this part of the hour's calls, only what the user asks for goes on.
const LITTLE: u64 = 10;

/// What GitHub counts apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Budget {
    /// Everything but GraphQL.
    Rest,
    /// GraphQL.
    GraphQl,
}

/// What an answer says about the limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Told {
    /// `Retry-After`.
    pub(crate) wait: Option<Duration>,
    /// The calls that are left.
    pub(crate) left: Option<u64>,
    /// Of how many.
    pub(crate) of: Option<u64>,
    /// Until there are all of them again.
    pub(crate) again: Option<Duration>,
}

impl Told {
    pub(crate) fn read(headers: &HeaderMap, now: SystemTime) -> Self {
        let text = |name: &str| headers.get(name).and_then(|value| value.to_str().ok()).map(str::trim);
        let number = |name: &str| {
            let value = text(&format!("x-ratelimit-{name}")).or_else(|| text(&format!("ratelimit-{name}")))?;
            value.parse::<u64>().ok()
        };
        let again = number("reset").map(|reset| {
            // A moment since 1970, or, as in the drafts of the IETF, so many seconds from now.
            if reset < 1_000_000_000 {
                Duration::from_secs(reset)
            } else {
                Duration::from_secs(reset).saturating_sub(now.duration_since(UNIX_EPOCH).unwrap_or_default())
            }
        });
        Self {
            wait: headers.get(RETRY_AFTER).and_then(|value| value.to_str().ok()).and_then(|value| patience(value, now)),
            left: number("remaining"),
            of: number("limit"),
            again: again.map(|time| time.min(LONGEST)),
        }
    }

    /// Whether an answer with this status refuses for a limit. `words` is what the service says.
    pub(crate) fn refuses(&self, status: u16, words: Option<&str>) -> bool {
        match status {
            429 => true,
            503 => self.wait.is_some(),
            // GitHub's second kind of limit is told in words alone at times.
            403 => self.wait.is_some() || self.left == Some(0) || words.is_some_and(|words| words.contains("secondary rate limit")),
            _ => false,
        }
    }

    /// How long to wait after such an answer, if it says so.
    fn patience(&self) -> Option<Duration> {
        self.wait.or_else(|| self.again.filter(|_| self.left == Some(0)))
    }
}

/// The value of `Retry-After`: seconds or a date.
fn patience(value: &str, now: SystemTime) -> Option<Duration> {
    let value = value.trim();
    let wait = if !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()) {
        value.parse().map_or(LONGEST, Duration::from_secs)
    } else {
        httpdate::parse_http_date(value).ok()?.duration_since(now).unwrap_or(Duration::ZERO)
    };
    Some(wait.min(LONGEST))
}

/// What is known of the limits of everybody at one host.
#[derive(Debug, Default)]
pub(crate) struct Book(Mutex<HashMap<(String, Budget), Entry>>);

#[derive(Debug, Clone, Copy, Default)]
struct Entry {
    /// Nothing is asked before.
    quiet: Option<Instant>,
    /// Nothing is asked in the background before.
    low: Option<Instant>,
    /// How often in a row it refused without saying how long.
    strikes: u32,
}

impl Book {
    fn entries(&self) -> MutexGuard<'_, HashMap<(String, Budget), Entry>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Writes down a good answer. `scale` makes real time of the service's.
    pub(crate) fn answered(&self, user: &str, budget: Budget, told: &Told, scale: impl Fn(Duration) -> Duration) {
        let mut entries = self.entries();
        let entry = entries.entry((user.to_owned(), budget)).or_default();
        // `quiet` never becomes shorter: an answer that comes while it lasts was asked for before.
        entry.strikes = 0;
        let is_low = matches!((told.left, told.of), (Some(left), Some(of)) if left.saturating_mul(LITTLE) < of) || told.left == Some(0);
        entry.low = told.again.filter(|_| is_low).map(|time| Instant::now() + scale(time));
        if told.left == Some(0) {
            entry.quiet = entry.quiet.max(entry.low);
        }
    }

    /// Writes down a refusal and says how long to wait. Of two waiting times the later one holds.
    pub(crate) fn refused(&self, user: &str, budget: Budget, told: &Told, scale: impl Fn(Duration) -> Duration) -> Duration {
        let mut entries = self.entries();
        let entry = entries.entry((user.to_owned(), budget)).or_default();
        let wait = told.patience().unwrap_or_else(|| {
            let wait = UNTOLD * 2_u32.pow(entry.strikes.min(6));
            entry.strikes += 1;
            wait
        });
        let until = Some(Instant::now() + scale(wait));
        entry.quiet = entry.quiet.max(until);
        // What is used up is counted apart; every other refusal means all calls.
        if told.left != Some(0) {
            for budget in [Budget::Rest, Budget::GraphQl] {
                let entry = entries.entry((user.to_owned(), budget)).or_default();
                entry.quiet = entry.quiet.max(until);
            }
        }
        wait
    }

    /// How long this user is to be quiet.
    pub(crate) fn quiet(&self, user: &str, budget: Budget) -> Option<Duration> {
        left(self.entries().get(&(user.to_owned(), budget))?.quiet)
    }

    /// How long whatever nobody asked for should wait.
    pub(crate) fn rest(&self, user: &str) -> Option<Duration> {
        let entries = self.entries();
        let of = |budget| entries.get(&(user.to_owned(), budget)).and_then(|entry| left(entry.quiet).max(left(entry.low)));
        of(Budget::Rest).max(of(Budget::GraphQl))
    }
}

fn left(until: Option<Instant>) -> Option<Duration> {
    until?.checked_duration_since(Instant::now()).filter(|time| !time.is_zero())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(headers: &[(&'static str, &str)]) -> Told {
        let mut map = HeaderMap::new();
        for (name, value) in headers {
            map.insert(*name, value.parse().unwrap());
        }
        Told::read(&map, UNIX_EPOCH + Duration::from_secs(1_700_000_000))
    }

    #[test]
    fn the_headers_of_every_service_are_read() {
        let seconds = |count| Some(Duration::from_secs(count));
        let github = told(&[("x-ratelimit-limit", "5000"), ("x-ratelimit-remaining", "4987"), ("x-ratelimit-reset", "1700000350")]);
        assert_eq!(github, Told { wait: None, left: Some(4987), of: Some(5000), again: seconds(350) });
        let gitlab =
            told(&[("ratelimit-limit", "60"), ("ratelimit-remaining", "0"), ("ratelimit-reset", "1700000030"), ("retry-after", "30")]);
        assert_eq!(gitlab, Told { wait: seconds(30), left: Some(0), of: Some(60), again: seconds(30) });
        assert_eq!(told(&[("ratelimit-reset", "42")]).again, seconds(42));
        assert_eq!(told(&[("x-ratelimit-reset", "99999999999999")]).again, Some(LONGEST));
        assert_eq!(told(&[("x-ratelimit-remaining", "many"), ("retry-after", "soon")]), Told::default());
        assert_eq!(told(&[("retry-after", "Tue, 14 Nov 2023 22:13:30 GMT")]).wait, seconds(10));
        assert_eq!(told(&[("retry-after", "Tue, 14 Nov 2023 22:00:00 GMT")]).wait, seconds(0));
    }

    #[test]
    fn a_limit_is_told_from_no() {
        let (none, wait, over) = (told(&[]), told(&[("retry-after", "5")]), told(&[("x-ratelimit-remaining", "0")]));
        assert!(none.refuses(429, None));
        assert!(!none.refuses(403, Some("Must have admin rights to Repository.")));
        assert!(none.refuses(403, Some("You have exceeded a secondary rate limit.")));
        assert!(wait.refuses(403, None) && over.refuses(403, None));
        assert!(wait.refuses(503, None) && !none.refuses(503, None));
        assert!(!wait.refuses(404, None) && !wait.refuses(200, None));
    }

    #[tokio::test]
    async fn waiting_grows_until_it_is_answered() {
        let book = Book::default();
        let same = |time| time;
        for minutes in [1, 2, 4] {
            assert_eq!(book.refused("7", Budget::Rest, &Told::default(), same), Duration::from_mins(minutes));
        }
        assert!(book.quiet("7", Budget::Rest).unwrap() > Duration::from_mins(3));
        // It means the other calls too, but nobody else.
        assert!(book.quiet("7", Budget::GraphQl).is_some());
        assert_eq!(book.quiet("8", Budget::Rest), None);
        // A call that was on its way ends the counting, but not the wait.
        book.answered("7", Budget::Rest, &Told::default(), same);
        assert!(book.quiet("7", Budget::Rest).is_some());
        assert_eq!(book.refused("7", Budget::Rest, &Told::default(), same), Duration::from_mins(1));
    }

    #[tokio::test]
    async fn the_later_of_two_waits_holds() {
        let book = Book::default();
        let wait = |seconds| Told { wait: Some(Duration::from_secs(seconds)), ..Told::default() };
        book.refused("7", Budget::Rest, &wait(3600), |time| time);
        book.refused("7", Budget::Rest, &wait(5), |time| time);
        book.refused("7", Budget::GraphQl, &wait(5), |time| time);
        for again in [Some(Duration::from_secs(5)), None] {
            book.answered("7", Budget::Rest, &Told { left: Some(0), of: Some(60), again, wait: None }, |time| time);
        }
        for budget in [Budget::Rest, Budget::GraphQl] {
            assert!(book.quiet("7", budget).unwrap() > Duration::from_mins(59), "{budget:?}");
        }
    }

    #[tokio::test]
    async fn the_last_calls_are_the_users() {
        let book = Book::default();
        let room = |left| Told { left: Some(left), of: Some(5000), again: Some(Duration::from_mins(20)), wait: None };
        book.answered("7", Budget::GraphQl, &room(500), |time| time);
        assert_eq!(book.rest("7"), None);
        book.answered("7", Budget::GraphQl, &room(499), |time| time);
        assert!(book.rest("7").unwrap() > Duration::from_mins(19));
        assert_eq!(book.quiet("7", Budget::GraphQl), None);
        book.answered("7", Budget::GraphQl, &room(0), |time| time);
        assert!(book.quiet("7", Budget::GraphQl).is_some());
        // Only this kind is used up.
        assert_eq!(book.quiet("7", Budget::Rest), None);
    }
}
