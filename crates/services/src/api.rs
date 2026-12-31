//! The API of one account's server: every call of every service goes through [`Api::ask`].

use std::{
    collections::HashSet,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, SystemTime},
};

use asya_for_git_auth::{Accounts, Pass};
use asya_for_git_model::{Account, Failure, FailureKind, RemoteAddress, ServiceKind, Transport};
use reqwest::{
    Method, RequestBuilder,
    header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, ETAG, IF_NONE_MATCH},
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use url::Url;

use crate::{
    cache::{Kept, Key},
    limits::{Budget, Told},
    links,
    network::{Answer, Network},
    reading::{Each, Whole, ssh_address, unexpected},
    text,
};

/// The most of an answer that is read. A hundred pull requests with the longest texts GitHub takes (65,536 characters) come close to half of it.
const LARGEST: usize = 16 * 1024 * 1024;
/// How often a call that changes nothing is tried again.
const TRIES: u32 = 2;
/// The first pause before that; each next one is twice as long.
const PAUSE: Duration = Duration::from_secs(1);
/// A wait the service asks for is waited out up to this. Longer ones are told.
const SHORT: Duration = Duration::from_secs(5);
/// The version of GitHub's REST API. The oldest Enterprise Server that is supported knows no newer one.
/// (docs.github.com/en/rest/about-the-rest-api/api-versions, 2026-12-31)
const GITHUB_VERSION: &str = "2022-11-28";

/// The most hosts for SSH that are taken from one server's answers.
const SSH_HOSTS: usize = 8;
/// The public services. No own server is believed that these are its own.
const PUBLIC: [&str; 3] = ["github.com", "gitlab.com", "bitbucket.org"];

/// The way to one server as one account.
pub(crate) struct Api {
    network: Network,
    accounts: Arc<Accounts>,
    pub(crate) account: Account,
    /// Where the API begins, without a slash at the end.
    base: Url,
    /// Where the server takes SSH, as its own answers say.
    ssh_hosts: Mutex<HashSet<String>>,
}

/// One call.
#[derive(Debug, Clone)]
pub(crate) struct Ask {
    method: Method,
    url: Url,
    body: Option<Vec<u8>>,
    budget: Budget,
    /// It changes nothing, so it may be asked twice.
    is_question: bool,
    /// It is asked again and again: the answer is kept for its `ETag`.
    is_polled: bool,
}

impl Ask {
    pub(crate) fn get(url: Url) -> Self {
        Self { method: Method::GET, url, body: None, budget: Budget::Rest, is_question: true, is_polled: false }
    }

    pub(crate) fn polled(url: Url) -> Self {
        Self { is_polled: true, ..Self::get(url) }
    }

    /// A call that changes something. It is sent once.
    pub(crate) fn post(url: Url, body: &Value) -> Self {
        Self { method: Method::POST, body: Some(body.to_string().into_bytes()), is_question: false, ..Self::get(url) }
    }

    /// A question that is asked with a body.
    pub(crate) fn question(url: Url, body: &Value) -> Self {
        Self { is_question: true, ..Self::post(url, body) }
    }
}

/// A call that came to nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Refusal {
    /// What the service answered. None if it didn't.
    pub(crate) status: Option<u16>,
    pub(crate) failure: Failure,
}

impl From<Refusal> for Failure {
    fn from(refusal: Refusal) -> Self {
        refusal.failure
    }
}

impl From<Failure> for Refusal {
    fn from(failure: Failure) -> Self {
        Self { status: None, failure }
    }
}

/// An answer of GraphQL, which may have a part of what was asked and an error for the rest.
#[derive(Debug)]
pub(crate) struct Partly<T> {
    pub(crate) data: T,
    pub(crate) failure: Option<Failure>,
}

impl Api {
    pub(crate) fn new(network: &Network, accounts: &Arc<Accounts>, account: &Account) -> Result<Self, Failure> {
        let base = Url::parse(&accounts.api(&account.id)).map_err(|_| unexpected("the address of the server can't be read"))?;
        Ok(Self { network: network.clone(), accounts: Arc::clone(accounts), account: account.clone(), base, ssh_hosts: Mutex::default() })
    }

    pub(crate) fn network(&self) -> &Network {
        &self.network
    }

    /// The address of the server for people, `https://…` without a slash at the end.
    pub(crate) fn web(&self) -> String {
        self.account.id.host.url()
    }

    /// An address below the API. Each part of the path is one, whatever is in it.
    pub(crate) fn url(&self, path: &[&str], query: &[(&str, &str)]) -> Url {
        let mut url = self.base.clone();
        if let Ok(mut segments) = url.path_segments_mut() {
            segments.pop_if_empty().extend(path);
        }
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        url
    }

    /// GraphQL stands beside the version of the other API: `/api/graphql` and `/api/v3`, or below a host of its own.
    fn graphql_url(&self) -> Url {
        let mut url = self.base.clone();
        let path = self.base.path().trim_end_matches('/');
        let folder = path.strip_suffix("/v3").or_else(|| path.strip_suffix("/v4")).unwrap_or(path);
        url.set_path(&format!("{folder}/graphql"));
        url
    }

    /// The address of a next page as the service gives it. Only the path and the question are taken from it, so that nothing leads the token
    /// elsewhere, and only if it is the same server's: own servers behind a proxy often write `http` there.
    pub(crate) fn next_url(&self, given: &str) -> Result<Url, Failure> {
        let elsewhere = || unexpected("the next page of a list lies at another server, and was not opened");
        let given = Url::parse(given).map_err(|_| elsewhere())?;
        let folder = format!("{}/", self.base.path().trim_end_matches('/'));
        let is_same = given.origin() == self.base.origin() || (given.scheme() == "http" && given.host_str() == self.base.host_str());
        if !is_same || !given.path().starts_with(&folder) || !given.username().is_empty() || given.password().is_some() {
            return Err(elsewhere());
        }
        let mut url = self.base.clone();
        url.set_path(given.path());
        url.set_query(given.query());
        Ok(url)
    }

    /// See [`crate::Service::rest`].
    pub(crate) fn rest(&self) -> Option<Duration> {
        let time = self.network.host(&self.base).book.rest(self.user())?;
        Some(Duration::from_secs(self.network.seconds(time)))
    }

    /// Whether a remote can be one of this server's. SSH may have a port and at the public services a host of its own.
    pub(crate) fn knows(&self, address: &RemoteAddress, others: &[&str]) -> bool {
        let host = &self.account.id.host;
        match address.transport() {
            Transport::Https => host.owns(address),
            // The remote stays as it is; asking about it goes over HTTPS.
            Transport::Http => address.host() == Some(host.name()),
            Transport::Ssh => address.host().is_some_and(|name| {
                name == host.name()
                    || others.contains(&name)
                    || self.ssh_hosts.lock().unwrap_or_else(PoisonError::into_inner).contains(name)
            }),
            Transport::Local => false,
        }
    }

    /// The address of a repository for SSH as the service gives it. Own servers often take SSH at a host of another name, which nothing else
    /// tells; so it is learned here for [`Self::knows`].
    pub(crate) fn ssh(&self, given: Option<&str>) -> Option<RemoteAddress> {
        let address = ssh_address(given)?;
        if let Some(name) = address.host() {
            let is_public = |public: &&str| name == *public || name.strip_suffix(*public).is_some_and(|rest| rest.ends_with('.'));
            let mut hosts = self.ssh_hosts.lock().unwrap_or_else(PoisonError::into_inner);
            if hosts.len() < SSH_HOSTS && !PUBLIC.iter().any(is_public) {
                hosts.insert(name.to_owned());
            }
        }
        Some(address)
    }

    /// The parts of a remote's path that name the repository, without the folder the server lies in. A part with dots alone is no name, and
    /// would lead out of the place where names stand.
    pub(crate) fn parts(&self, address: &RemoteAddress) -> Result<Vec<String>, Failure> {
        let mut parts = address.repository();
        if address.transport() != Transport::Ssh
            && let Some((_, folder)) = self.account.id.host.as_str().split_once('/')
        {
            let folder: Vec<&str> = folder.split('/').collect();
            if parts.len() > folder.len() && parts.iter().zip(&folder).all(|(part, own)| part == own) {
                parts.drain(..folder.len());
            }
        }
        if parts.len() < 2 || parts.iter().any(|part| part == "." || part == "..") {
            return Err(Failure::new(FailureKind::NotFound));
        }
        Ok(parts)
    }

    fn user(&self) -> &str {
        &self.account.id.user
    }

    fn host_name(&self) -> &str {
        self.account.id.host.name()
    }

    fn request(&self, ask: &Ask, kept: Option<&Kept>, pass: &Pass) -> Result<RequestBuilder, Failure> {
        let authorization = pass.authorization().map_err(|error| error.failure(&self.account.id.host))?;
        let request = self.network.request(ask.method.clone(), &ask.url).map_err(|trouble| trouble.failure(self.host_name()))?;
        let mut request = request.header(AUTHORIZATION, authorization);
        request = match self.account.id.service {
            ServiceKind::GitHub => request.header(ACCEPT, "application/vnd.github+json").header("x-github-api-version", GITHUB_VERSION),
            _ => request.header(ACCEPT, "application/json"),
        };
        if let Some(kept) = kept {
            request = request.header(IF_NONE_MATCH, kept.etag.clone());
        }
        if let Some(body) = &ask.body {
            request = request.header(CONTENT_TYPE, "application/json").body(body.clone());
        }
        Ok(request)
    }

    /// Asks, and gives the answer if it is a good one.
    ///
    /// A token the server doesn't take is renewed once. What changes nothing is tried again when the connection breaks or the server has
    /// trouble, and after a short wait it asked for. Dropping the future stops all of it.
    pub(crate) async fn ask(&self, ask: Ask) -> Result<Answer, Refusal> {
        let host = self.network.host(&ask.url);
        let scale = |time| self.network.scaled(time);
        let key = Key { account: self.account.id.clone(), url: ask.url.to_string() };
        let kept = if ask.is_polled { self.network.with_cache(|cache| cache.get(&key)) } else { None };
        let (mut tries, mut is_renewed) = (0, false);
        loop {
            let pass = self.accounts.for_api(&self.account.id, &ask.url).await.map_err(|error| error.failure(&self.account.id.host))?;
            let request = self.request(&ask, kept.as_ref(), &pass)?;
            let turn = host.turn().await;
            // Only now: while this one waited for its turn, another may have been told that all have to wait.
            if let Some(time) = host.book.quiet(self.user(), ask.budget) {
                drop(turn);
                if time > scale(SHORT) {
                    return Err(Failure::new(FailureKind::Wait(self.network.seconds(time))).into());
                }
                tokio::time::sleep(time).await;
                continue;
            }
            let answer = match self.network.send(request, LARGEST).await {
                Ok(answer) => answer,
                Err(crate::network::Trouble::Offline) if ask.is_question && tries < TRIES => {
                    drop(turn);
                    self.pause(tries).await;
                    tries += 1;
                    continue;
                }
                Err(trouble) => return Err(trouble.failure(self.host_name()).into()),
            };
            let told = Told::read(&answer.headers, SystemTime::now());
            let words = if answer.is_success() { None } else { text::words(&answer.body) };
            let wait = if told.refuses(answer.status, words.as_deref()) {
                Some(host.book.refused(self.user(), ask.budget, &told, scale))
            } else {
                host.book.answered(self.user(), ask.budget, &told, scale);
                None
            };
            // The limits are written down, so whoever is next sees them.
            drop(turn);
            if let Some(wait) = wait {
                if ask.is_question && tries < TRIES && wait <= SHORT {
                    tries += 1;
                    continue;
                }
                // Another refusal may have asked for more.
                let whole = host.book.quiet(self.user(), ask.budget).map_or(0, |time| self.network.seconds(time)).max(wait.as_secs());
                let failure = self.failure(&answer, FailureKind::Wait(whole), pass.token().expose());
                return Err(Refusal { status: Some(answer.status), failure });
            }
            if answer.status == 401 && !self.is_known_user(&answer) {
                if is_renewed {
                    let failure = self.failure(&answer, FailureKind::SignIn(self.host_name().to_owned()), pass.token().expose());
                    return Err(Refusal { status: Some(401), failure });
                }
                // Nothing was done, so this may be sent again, whatever it is.
                self.accounts.refused(&self.account.id, &pass).await;
                is_renewed = true;
                continue;
            }
            if answer.status == 304
                && let Some(kept) = kept
            {
                return Ok(Answer { status: 200, headers: kept.headers, body: kept.body });
            }
            if answer.is_success() {
                if ask.is_polled
                    && let Some(etag) = answer.headers.get(ETAG)
                {
                    let kept = Kept { etag: etag.clone(), headers: answer.headers.clone(), body: Arc::clone(&answer.body) };
                    self.network.with_cache(|cache| cache.put(key, kept));
                }
                return Ok(answer);
            }
            if matches!(answer.status, 500 | 502 | 503 | 504) && ask.is_question && tries < TRIES {
                self.pause(tries).await;
                tries += 1;
                continue;
            }
            let failure = self.failure(&answer, what_it_means(&answer, words), pass.token().expose());
            return Err(Refusal { status: Some(answer.status), failure });
        }
    }

    /// Data Center answers 401 also to somebody it knows who may not do something, and names them then in a header.
    /// (developer.atlassian.com/server/bitbucket/rest: "The currently authenticated user has insufficient permissions…")
    fn is_known_user(&self, answer: &Answer) -> bool {
        self.account.id.service == ServiceKind::BitbucketDataCenter
            && answer.headers.get("x-ausername").is_some_and(|name| !name.is_empty())
    }

    async fn pause(&self, tries: u32) {
        tokio::time::sleep(self.network.scaled(jittered(PAUSE * 2_u32.pow(tries)))).await;
    }

    /// A failure with the service's own words in its details.
    fn failure(&self, answer: &Answer, kind: FailureKind, secret: &str) -> Failure {
        let clean = |words: &str| text::cleaned(words, Some(secret));
        let kind = match kind {
            FailureKind::RefusedByRule(words) => FailureKind::RefusedByRule(clean(&words)),
            other => other,
        };
        let mut details = text::words(&answer.body).map(|words| clean(&words)).unwrap_or_default();
        if (300..400).contains(&answer.status) {
            "The service sends us to another address, which was not opened: the repository may have moved.".clone_into(&mut details);
        } else if answer.headers.contains_key("x-github-sso") && answer.status == 403 {
            // docs.github.com/en/rest/authentication, "Authenticating to the REST API with an OAuth token … SAML single sign-on"
            details = format!("The organization wants you to sign in to it in the browser first. {details}");
        }
        if details.is_empty() {
            details = format!("The service answered with the status {}.", answer.status);
        }
        Failure::with_details(kind, details)
    }

    /// The JSON of an answer.
    pub(crate) fn read<T: DeserializeOwned>(answer: &Answer) -> Result<T, Failure> {
        let kind = answer.kind();
        if kind != "application/json" && !kind.ends_with("+json") {
            return Err(unexpected("no data but something of another kind, as a proxy or a page for signing in gives it"));
        }
        serde_json::from_slice(&answer.body).map_err(|error| {
            // Only where and of which kind: what stands there may be anybody's.
            tracing::debug!(line = error.line(), column = error.column(), kind = ?error.classify(), "an answer can't be read");
            unexpected("the data can't be read")
        })
    }

    /// Asks for JSON.
    pub(crate) async fn json<T: DeserializeOwned>(&self, ask: Ask) -> Result<T, Refusal> {
        Ok(Self::read(&self.ask(ask).await?)?)
    }

    /// Asks for a list whose next page is told in a `Link` header.
    pub(crate) async fn list<T: DeserializeOwned>(&self, ask: Ask) -> Result<(Each<T>, Option<Url>), Refusal> {
        let answer = self.ask(ask).await?;
        let items = Self::read(&answer)?;
        let next = links::next(&answer.headers).map(|next| self.next_url(&next)).transpose()?;
        Ok((items, next))
    }

    /// The same to its end, or for so many pages.
    pub(crate) async fn whole_list<T: DeserializeOwned>(&self, first: Url, most: usize) -> Result<Whole<T>, Refusal> {
        let mut all = Whole::default();
        let mut at = Some(first);
        for _ in 0..most {
            let Some(url) = at else { return Ok(all) };
            let (items, next) = self.list(Ask::get(url)).await?;
            all.add(items);
            at = next;
        }
        all.is_partial |= at.is_some();
        Ok(all)
    }

    /// Asks with GraphQL.
    pub(crate) async fn graphql<T: DeserializeOwned>(&self, query: &str, variables: Value) -> Result<Partly<T>, Failure> {
        #[derive(serde::Deserialize)]
        struct Reply {
            data: Option<Value>,
            #[serde(default)]
            errors: Each<Wrong>,
        }
        #[derive(serde::Deserialize)]
        struct Wrong {
            #[serde(default)]
            message: String,
            /// GitHub's word for it: docs.github.com/en/graphql/overview/rate-limits-and-query-limits-for-the-graphql-api. GitLab has none.
            #[serde(rename = "type")]
            kind: Option<String>,
        }
        let ask = Ask { budget: Budget::GraphQl, ..Ask::question(self.graphql_url(), &json!({ "query": query, "variables": variables })) };
        let answer = self.ask(ask).await?;
        let reply: Reply = Self::read(&answer)?;
        let failure = reply.errors.0.first().map(|wrong| {
            let kind = match wrong.kind.as_deref() {
                Some("NOT_FOUND") => FailureKind::NotFound,
                Some("FORBIDDEN" | "INSUFFICIENT_SCOPES") => FailureKind::NoPermission,
                // It comes with a status of 200.
                Some("RATE_LIMITED" | "RATE_LIMIT") => {
                    let told = Told { left: Some(0), ..Told::read(&answer.headers, SystemTime::now()) };
                    let host = self.network.host(&self.base);
                    FailureKind::Wait(host.book.refused(self.user(), Budget::GraphQl, &told, |time| self.network.scaled(time)).as_secs())
                }
                _ => FailureKind::Unknown,
            };
            Failure::with_details(kind, text::cleaned(&wrong.message, None))
        });
        let data = reply
            .data
            .filter(|data| !data.is_null())
            .and_then(|data| serde_json::from_value::<T>(data).inspect_err(crate::reading::unread).ok());
        match (data, failure) {
            (Some(data), failure) => Ok(Partly { data, failure }),
            (None, Some(failure)) => Err(failure),
            (None, None) => Err(unexpected("the data can't be read")),
        }
    }
}

/// What a refusal means for the user, whatever was asked. `words` is what the service says.
fn what_it_means(answer: &Answer, words: Option<String>) -> FailureKind {
    match answer.status {
        // Of somebody the service knows: `Api::is_known_user`.
        401 | 403 => FailureKind::NoPermission,
        300..400 | 404 | 410 => FailureKind::NotFound,
        400..500 => words.map_or(FailureKind::Unknown, FailureKind::RefusedByRule),
        500.. => FailureKind::ServiceTrouble(answer.status),
        _ => FailureKind::Unknown,
    }
}

/// What an account may not see, or a server doesn't have, is left out.
pub(crate) fn if_told<T>(answer: Result<T, Refusal>) -> Result<Option<T>, Failure> {
    match answer {
        Ok(it) => Ok(Some(it)),
        Err(refusal) if matches!(refusal.failure.kind, FailureKind::NotFound | FailureKind::NoPermission) => Ok(None),
        Err(refusal) => Err(refusal.failure),
    }
}

/// The same, and notes when it is there but kept from this account.
pub(crate) fn if_shown<T>(answer: Result<T, Refusal>, is_partial: &mut bool) -> Result<Option<T>, Failure> {
    *is_partial |= answer.as_ref().is_err_and(|refusal| refusal.failure.kind == FailureKind::NoPermission);
    if_told(answer)
}

/// Turns a refusal to make something into "it exists already" where the service says that in words; none has another sign for it.
pub(crate) fn when_made(refusal: Refusal, name: &str) -> Failure {
    let words = refusal.failure.details.to_lowercase();
    let exists = refusal.status == Some(409)
        || ["already exist", "already been taken", "already taken", "already in use"].iter().any(|sign| words.contains(sign));
    if exists && matches!(refusal.status, Some(400 | 409 | 422)) {
        return Failure { kind: FailureKind::Exists(name.to_owned()), ..refusal.failure };
    }
    refusal.failure
}

/// Between half of it and all of it, so that not everybody comes back in one moment.
fn jittered(time: Duration) -> Duration {
    // Without random numbers there is no jitter, and nothing is lost.
    let part = getrandom::u32().map_or(1.0, |number| f64::from(number) / f64::from(u32::MAX));
    time.mul_f64(0.5 + part / 2.0)
}

/// Asks again and again until something is there: 1, 2, 4 and then every 8 seconds, for five minutes. GitHub names that time for a fork.
/// (docs.github.com/en/rest/repos/forks)
pub(crate) async fn until_ready<T, F>(network: &Network, mut look: impl FnMut() -> F) -> Result<T, Failure>
where
    F: Future<Output = Result<Option<T>, Failure>>,
{
    let (mut waited, mut pause) = (Duration::ZERO, Duration::from_secs(1));
    while waited < Duration::from_mins(5) {
        if let Some(it) = look().await? {
            return Ok(it);
        }
        tokio::time::sleep(network.scaled(pause)).await;
        waited += pause;
        pause = (pause * 2).min(Duration::from_secs(8));
    }
    Err(Failure::with_details(
        FailureKind::Unknown,
        "The service is still making the copy. It will be in the list of repositories when it is done.",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(status: u16) -> Answer {
        Answer { status, headers: reqwest::header::HeaderMap::new(), body: Vec::new().into() }
    }

    #[test]
    fn refusals_are_told_apart() {
        let means = |status, words: Option<&str>| what_it_means(&answer(status), words.map(str::to_owned));
        assert_eq!(means(403, Some("no")), FailureKind::NoPermission);
        assert_eq!(means(401, None), FailureKind::NoPermission);
        for status in [301, 302, 307, 404, 410] {
            assert_eq!(means(status, None), FailureKind::NotFound);
        }
        assert_eq!(means(422, Some("Title is too short")), FailureKind::RefusedByRule("Title is too short".to_owned()));
        assert_eq!(means(422, None), FailureKind::Unknown);
        assert_eq!(means(502, Some("no")), FailureKind::ServiceTrouble(502));
    }

    #[test]
    fn a_name_that_is_taken_is_told() {
        let made = |status, words: &str| {
            let failure = Failure::with_details(FailureKind::RefusedByRule(words.to_owned()), words);
            when_made(Refusal { status: Some(status), failure }, "lighthouse").kind
        };
        let exists = FailureKind::Exists("lighthouse".to_owned());
        assert_eq!(made(422, "Repository creation failed. name already exists on this account"), exists);
        assert_eq!(made(400, "name has already been taken"), exists);
        assert_eq!(made(409, "This repository URL is already taken."), exists);
        assert_eq!(made(422, "name is too long"), FailureKind::RefusedByRule("name is too long".to_owned()));
        assert_eq!(made(403, "already exists"), FailureKind::RefusedByRule("already exists".to_owned()));
    }

    #[test]
    fn jitter_stays_within_half() {
        for _ in 0..100 {
            let time = jittered(Duration::from_secs(4));
            assert!(time >= Duration::from_secs(2) && time <= Duration::from_secs(4));
        }
    }
}
