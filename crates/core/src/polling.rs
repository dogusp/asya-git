//! News of the user's own pull requests in the open repository. There is no server of ours, so the service is asked now and then (docs/ARCHITECTURE.md
//! §8): every 5 minutes while the window is seen, every 15 otherwise, and not while the service wants to be left alone. In between, what is shown is asked
//! for again when the user comes back to the window, perhaps from the page where they opened a pull request, and after a fetch, pull or push.

use std::time::{Duration, SystemTime};

use asya_for_git_model::{CheckState, Failure, FailureKind, PullRequest, PullRequestState, RepositoryId, ReviewVerdict};
use asya_for_git_services::Talk;
use asya_for_git_store::Notifications;
use tokio::time::{Instant, sleep_until};

use crate::{Event, Part, Repo};

const SEEN: Duration = Duration::from_mins(5);
const UNSEEN: Duration = Duration::from_mins(15);
/// What is shown is asked for again at most this often, however often the user comes and goes.
const SHOWN: Duration = Duration::from_secs(10);
/// So many of the user's pull requests are looked at each time, the last changed first.
const MOST: usize = 10;

/// Something the user may want to hear of while the window is not looked at. All texts are a stranger's and plain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct News {
    /// The repository.
    pub repository: RepositoryId,
    /// The pull request.
    pub number: u64,
    /// For the notification: a later one of the same kind takes the place of this.
    pub id: String,
    /// "Checks failed", "samrivera approved".
    pub title: String,
    /// The pull request and what was said.
    pub text: String,
    /// The page to open.
    pub page: String,
}

/// News with what they are known by, so that nobody hears of them twice, also after a restart. That has numbers and keys of the service in it, no names.
type Known = (String, News);

/// What is new about one pull request of the user `login`.
fn news(repository: RepositoryId, login: &str, request: &PullRequest, talk: &Talk, wanted: &Notifications) -> Vec<Known> {
    let number = request.number;
    let about = |kind: &str, key: &str, title: String, said: &str, page: &str| {
        let first = said.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default();
        let text = if first.is_empty() { request.title.clone() } else { format!("{}\n{first}", request.title) };
        let news = News { repository, number, id: format!("{kind}-{}-{number}", repository.0), title, text, page: page.to_owned() };
        (format!("{kind}:{}:{number}:{key}", repository.0), news)
    };
    let mut all = Vec::new();
    if wanted.failed_checks && request.checks == Some(CheckState::Failed) {
        all.push(about("checks", request.head.as_str(), "Checks failed".to_owned(), "", &request.page));
    }
    let others = |author: &str| !author.eq_ignore_ascii_case(login);
    for review in talk.reviews.iter().filter(|review| wanted.reviews && others(&review.author)) {
        let did = match review.verdict {
            ReviewVerdict::Approved => "approved",
            ReviewVerdict::ChangesRequested => "asked for changes",
            ReviewVerdict::Commented => "commented",
        };
        all.push(about("review", &review.key, format!("{} {did}", review.author), &review.body, &review.page));
    }
    for comment in talk.comments.iter().filter(|comment| wanted.comments && others(&comment.author)) {
        all.push(about("comment", &comment.key, format!("{} commented", comment.author), &comment.body, &comment.page));
    }
    all
}

impl Repo {
    /// Asks the service as long as the repository is open.
    pub(crate) async fn ask_now_and_then(&self) {
        // What was said before the repository was opened is no news.
        let mut since = SystemTime::now();
        let mut is_first = true;
        loop {
            let begun = SystemTime::now();
            match self.ask_for_news(since, is_first).await {
                Ok(()) => (since, is_first) = (begun, false),
                // Nobody is signed in, or nobody answers: the toolbar says so, and the next time it is asked from the same moment on.
                Err(failure) => tracing::debug!(kind = crate::repo::kind_name(&failure), "no news from the service"),
            }
            let wait = if self.is_seen() { SEEN } else { UNSEEN };
            let mut told = Instant::now();
            let next = told + wait.max(self.rest());
            loop {
                tokio::select! {
                    () = sleep_until(next) => break,
                    () = self.0.wanted.notified() => {}
                }
                sleep_until(told + SHOWN.max(self.rest())).await;
                told = Instant::now();
                // Whoever wanted it in the meantime gets this one.
                tokio::select! {
                    biased;
                    () = self.0.wanted.notified() => {}
                    () = std::future::ready(()) => {}
                }
                // Whoever shows something of the service asks for it.
                self.tell(Event::Changed(self.0.id, Part::Service));
            }
        }
    }

    /// How long the service wants to be left alone.
    fn rest(&self) -> Duration {
        self.known_service().and_then(|service| service.rest()).unwrap_or_default()
    }

    /// What is shown of the service may be out of date, as the user comes from somewhere else, perhaps from its page. [`Part::Service`] is told soon.
    pub fn ask_service_soon(&self) {
        self.0.wanted.notify_one();
    }

    /// `is_first`: a verdict without a time may be an old one, so it is only remembered.
    async fn ask_for_news(&self, since: SystemTime, is_first: bool) -> Result<(), Failure> {
        let store = &self.0.core.parts.store;
        let wanted = store.settings().notifications.clone();
        let nobody = || Failure::new(FailureKind::SignIn(String::new()));
        let account = self.account().ok_or_else(nobody)?;
        let login = store.state().accounts().iter().find(|saved| saved.account.id == account).map(|saved| saved.account.login.clone());
        let login = login.ok_or_else(nobody)?;
        let page = self.pull_requests(None).await?;
        self.tell(Event::Changed(self.0.id, Part::Service));
        if !wanted.enabled {
            return Ok(());
        }
        let is_mine = |request: &&PullRequest| {
            request.author.eq_ignore_ascii_case(&login) && matches!(request.state, PullRequestState::Open | PullRequestState::Draft)
        };
        for request in page.items.iter().filter(is_mine).take(MOST) {
            let talk = if wanted.reviews || wanted.comments { self.talk(request.number, since).await? } else { Talk::default() };
            let timeless: Vec<_> = talk.reviews.iter().filter(|review| review.time.is_none()).map(|review| review.key.clone()).collect();
            for (known, news) in news(self.0.id, &login, request, &talk, &wanted) {
                let is_old = is_first && timeless.iter().any(|key| known.ends_with(&format!(":{key}")));
                if store.change_state(|state| state.tell_once(&known)) && !is_old {
                    self.tell(Event::News(news));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use asya_for_git_model::{BranchName, Comment, ObjectId, Review};

    use super::*;

    fn request() -> PullRequest {
        PullRequest {
            number: 5,
            title: "Turn the lamp".into(),
            body: String::new(),
            author: "mara".into(),
            opened: SystemTime::UNIX_EPOCH,
            updated: SystemTime::UNIX_EPOCH,
            state: PullRequestState::Open,
            into: BranchName::new("main").unwrap(),
            from: BranchName::new("bow").unwrap(),
            head: ObjectId::parse(&"a".repeat(40)).unwrap(),
            from_repository: None,
            from_fork: false,
            page: "https://github.com/a/b/pull/5".into(),
            checks: Some(CheckState::Failed),
        }
    }

    fn talk() -> Talk {
        let (key, body) = ("9".to_owned(), "\n  Good. \nMore".to_owned());
        let review = |author: &str| Review {
            key: key.clone(),
            author: author.into(),
            verdict: ReviewVerdict::Approved,
            body: body.clone(),
            time: None,
            page: String::new(),
        };
        let comment =
            Comment { key: "9".into(), author: "MARA".into(), body: "mine".into(), time: SystemTime::UNIX_EPOCH, page: String::new() };
        Talk { reviews: vec![review("sam"), review("mara")], comments: vec![comment] }
    }

    #[test]
    fn what_others_did_is_news_and_what_the_user_did_is_not() {
        let all = news(RepositoryId(3), "mara", &request(), &talk(), &Notifications::default());
        let titles: Vec<_> = all.iter().map(|(_, news)| news.title.as_str()).collect();
        assert_eq!(titles, ["Checks failed", "sam approved"]);
        assert_eq!(all[1].1.text, "Turn the lamp\nGood.");
        assert_eq!(all[1].0, "review:3:5:9");
        assert!(all[0].0.ends_with(&"a".repeat(40)), "the next commit may fail anew");
    }

    /// Nobody answers. That is no news, and nothing to disturb the user with.
    #[tokio::test(flavor = "multi_thread")]
    async fn offline_it_is_quiet() {
        let yard = crate::common::yard();
        // The stand-in for the service is a place where nobody listens.
        let id = crate::common::sign_in(&yard).await;
        let root = yard.boat("lamp", &[("a", "one\n")]);
        yard.git(&root, &["remote", "add", "origin", "https://github.com/harbour/lamp.git"]);
        let repo = yard.open(&root).await;
        assert_eq!(repo.account(), Some(id));
        let asked = repo.ask_for_news(SystemTime::now(), false).await;
        assert_eq!(asked.unwrap_err().kind, FailureKind::Offline);
        let is_loud = |event: &Event| {
            matches!(event, Event::News(_) | Event::Background(..) | Event::SignInAgain(_) | Event::Changed(_, Part::Service))
        };
        let events = yard.events.lock().unwrap();
        assert!(!events.iter().any(is_loud), "{events:?}");
    }

    #[test]
    fn what_is_switched_off_is_not_told() {
        let mut off = Notifications::default();
        (off.failed_checks, off.reviews) = (false, false);
        assert!(news(RepositoryId(3), "mara", &request(), &talk(), &off).is_empty());
    }
}
