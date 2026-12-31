//! The way to the services: HTTPS only, no redirects, limits on time and size, at most four calls at a time to each host.

use std::{
    collections::HashMap,
    error::Error,
    fmt, io,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use asya_for_git_model::{AccountId, Failure, FailureKind};
use reqwest::{Client, Method, RequestBuilder, header::HeaderMap, redirect::Policy};
use tokio::sync::{Semaphore, SemaphorePermit};
use url::Url;

use crate::{cache::Cache, limits::Book};

/// To reach a server at all.
const CONNECT: Duration = Duration::from_secs(15);
/// For one call with its whole answer. GitHub itself gives up after 10 seconds, large lists of a slow own server take longer.
const WHOLE: Duration = Duration::from_secs(40);
/// Calls at a time for each host.
const AT_ONCE: usize = 4;

/// The way to all services. There is one in the app; its clones share it.
#[derive(Clone)]
pub struct Network(Arc<Inner>);

struct Inner {
    client: Client,
    second: Duration,
    /// None but in tests: only `stand_in` fills it.
    stand_in: Option<String>,
    hosts: Mutex<HashMap<String, Arc<Host>>>,
    cache: Mutex<Cache>,
}

/// What is known of one host.
#[derive(Debug)]
pub(crate) struct Host {
    turns: Semaphore,
    pub(crate) book: Book,
}

impl Host {
    /// Waits for a turn. It lasts until it is dropped, and there is always one: nobody closes the semaphore.
    pub(crate) async fn turn(&self) -> Option<SemaphorePermit<'_>> {
        self.turns.acquire().await.ok()
    }
}

/// An answer, read to its end.
#[derive(Debug, Clone)]
pub(crate) struct Answer {
    pub(crate) status: u16,
    pub(crate) headers: HeaderMap,
    pub(crate) body: Arc<[u8]>,
}

impl Answer {
    pub(crate) fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// The media type without its parameters, in small letters.
    pub(crate) fn kind(&self) -> String {
        let kind = self.headers.get(reqwest::header::CONTENT_TYPE).and_then(|value| value.to_str().ok()).unwrap_or_default();
        kind.split(';').next().unwrap_or_default().trim().to_ascii_lowercase()
    }
}

/// Why there is no answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Trouble {
    /// The host was not reached, or the connection broke.
    Offline,
    /// No secure connection.
    Certificate,
    /// The answer goes on and on.
    TooLong,
    /// Nothing may be sent there.
    NotAllowed,
}

impl Trouble {
    pub(crate) fn failure(self, host: &str) -> Failure {
        match self {
            Self::Offline => Failure::new(FailureKind::Offline),
            Self::Certificate => Failure::new(FailureKind::Certificate(host.to_owned())),
            Self::TooLong => Failure::with_details(FailureKind::Unknown, "The service's answer is far too long."),
            Self::NotAllowed => {
                Failure::with_details(FailureKind::Unknown, "This address is not asked: it is not one of the service's over HTTPS.")
            }
        }
    }
}

impl Network {
    /// The way to the real ones.
    ///
    /// # Errors
    /// If the system lets no secure connection be made.
    pub fn new() -> Result<Self, Failure> {
        Self::with(settings().https_only(true), Duration::from_secs(1), None)
    }

    /// For tests: only `address`, a plain `http://127.0.0.1:…`, is reached, and every waiting second lasts `second`. Pictures of a host are looked
    /// for below `/picture-host/<host>/` there.
    ///
    /// # Errors
    /// If the system lets no connection be made.
    #[cfg(feature = "test-endpoints")]
    pub fn stand_in(address: &str, second: Duration) -> Result<Self, Failure> {
        Self::with(settings().no_proxy(), second, Some(address.trim_end_matches('/').to_owned()))
    }

    fn with(settings: reqwest::ClientBuilder, second: Duration, stand_in: Option<String>) -> Result<Self, Failure> {
        let client = settings
            .build()
            .map_err(|_| Failure::with_details(FailureKind::Unknown, "No secure connection can be made on this computer."))?;
        Ok(Self(Arc::new(Inner { client, second, stand_in, hosts: Mutex::default(), cache: Mutex::default() })))
    }

    /// Forgets the answers that were kept for an account, once it is signed out and its [`Service`](crate::Service) is gone. What is known of
    /// the service's limits stays, as those hold for whoever signs in again.
    pub fn forget(&self, account: &AccountId) {
        self.with_cache(|cache| cache.forget(account));
    }

    /// The service's time in ours, which differ in tests only.
    pub(crate) fn scaled(&self, time: Duration) -> Duration {
        if self.0.second == Duration::from_secs(1) { time } else { self.0.second.mul_f64(time.as_secs_f64()) }
    }

    /// The way back, in whole seconds and rounded up, or nobody would wait for the last one.
    pub(crate) fn seconds(&self, time: Duration) -> u64 {
        let whole = time.as_nanos().div_ceil(self.0.second.as_nanos().max(1));
        u64::try_from(whole).unwrap_or(u64::MAX)
    }

    pub(crate) fn host(&self, url: &Url) -> Arc<Host> {
        let mut hosts = self.0.hosts.lock().unwrap_or_else(PoisonError::into_inner);
        let new = || Arc::new(Host { turns: Semaphore::new(AT_ONCE), book: Book::default() });
        Arc::clone(hosts.entry(url.origin().ascii_serialization()).or_insert_with(new))
    }

    pub(crate) fn with_cache<T>(&self, work: impl FnOnce(&mut Cache) -> T) -> T {
        work(&mut self.0.cache.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Where a picture is really fetched.
    pub(crate) fn picture_url(&self, url: &Url) -> Result<Url, Trouble> {
        let Some(stand_in) = &self.0.stand_in else { return Ok(url.clone()) };
        let rest = &url[url::Position::BeforePath..url::Position::AfterQuery];
        Url::parse(&format!("{stand_in}/picture-host/{}{rest}", url.host_str().unwrap_or_default())).map_err(|_| Trouble::NotAllowed)
    }

    /// Begins a call.
    pub(crate) fn request(&self, method: Method, url: &Url) -> Result<RequestBuilder, Trouble> {
        let is_allowed = if self.0.stand_in.is_some() {
            url.scheme() == "http" && url.host_str() == Some("127.0.0.1")
        } else {
            url.scheme() == "https" && url.host_str().is_some()
        };
        let is_plain = url.username().is_empty() && url.password().is_none();
        if is_allowed && is_plain { Ok(self.0.client.request(method, url.clone())) } else { Err(Trouble::NotAllowed) }
    }

    /// Sends a call and reads at most `largest` bytes. Whoever calls this has a [`Host::turn`].
    pub(crate) async fn send(&self, request: RequestBuilder, largest: usize) -> Result<Answer, Trouble> {
        let mut response = request.send().await.map_err(|error| kind(&error))?;
        if response.content_length().is_some_and(|length| u64::try_from(largest).is_ok_and(|largest| length > largest)) {
            return Err(Trouble::TooLong);
        }
        let (status, headers) = (response.status().as_u16(), response.headers().clone());
        let mut body = Vec::new();
        while let Some(piece) = response.chunk().await.map_err(|error| kind(&error))? {
            if body.len() + piece.len() > largest {
                return Err(Trouble::TooLong);
            }
            body.extend_from_slice(&piece);
        }
        Ok(Answer { status, headers, body: body.into() })
    }
}

impl fmt::Debug for Network {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The cache has answers of the services in it.
        f.debug_struct("Network").finish_non_exhaustive()
    }
}

fn settings() -> reqwest::ClientBuilder {
    Client::builder()
        // GitHub refuses calls without a name.
        .user_agent(concat!("asya-for-git/", env!("CARGO_PKG_VERSION")))
        // A redirect would carry the token to an address nobody checked.
        .redirect(Policy::none())
        // What is repeated is decided in `api`, where it is known what may be.
        .retry(reqwest::retry::never())
        .referer(false)
        .connect_timeout(CONNECT)
        .timeout(WHOLE)
}

/// What an error of the connection means. The error itself has the address in it and goes no further.
fn kind(error: &reqwest::Error) -> Trouble {
    if error.is_builder() {
        Trouble::NotAllowed
    } else if error.is_connect() && error.source().is_some_and(is_not_secure) {
        Trouble::Certificate
    } else {
        Trouble::Offline
    }
}

/// Whether TLS is why there is no connection: tokio-rustls hands on what rustls says as `InvalidData`, and hyper-rustls wraps that once more.
fn is_not_secure(error: &(dyn Error + 'static)) -> bool {
    let mut cause = Some(error);
    while let Some(inner) = cause {
        if let Some(told) = inner.downcast_ref::<io::Error>() {
            if told.kind() == io::ErrorKind::InvalidData {
                return true;
            }
            // `source()` of an `io::Error` is that of what it wraps, and passes over the wrapped one itself.
            if let Some(wrapped) = told.get_ref()
                && is_not_secure(wrapped)
            {
                return true;
            }
        }
        cause = inner.source();
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_https_is_asked() {
        let network = Network::new().unwrap();
        let allowed = |url: &str| network.request(Method::GET, &Url::parse(url).unwrap()).is_ok();
        assert!(allowed("https://api.github.com/user"));
        for url in [
            "http://api.github.com/user",
            "http://127.0.0.1/user",
            "https://a:b@api.github.com/user",
            "https://a@api.github.com/user",
            "file:///etc/passwd",
        ] {
            assert!(!allowed(url), "{url}");
        }
    }

    #[test]
    fn time_is_the_real_one() {
        let network = Network::new().unwrap();
        assert_eq!(network.scaled(Duration::from_millis(1500)), Duration::from_millis(1500));
        assert_eq!(network.seconds(Duration::from_millis(1500)), 2);
        assert_eq!(network.seconds(Duration::ZERO), 0);
    }

    #[test]
    fn trouble_with_tls_is_found_however_deep_it_lies() {
        let rustls = || io::Error::new(io::ErrorKind::InvalidData, "invalid peer certificate: UnknownIssuer");
        assert!(is_not_secure(&rustls()));
        assert!(is_not_secure(&io::Error::other(io::Error::other(rustls()))));
        assert!(!is_not_secure(&io::Error::other(io::Error::from(io::ErrorKind::ConnectionRefused))));
    }

    #[test]
    fn hosts_are_told_apart() {
        let network = Network::new().unwrap();
        let host = |url: &str| network.host(&Url::parse(url).unwrap());
        assert!(Arc::ptr_eq(&host("https://git.example/a"), &host("https://git.example:443/b")));
        assert!(!Arc::ptr_eq(&host("https://git.example/a"), &host("https://git.example:8443/a")));
    }
}
