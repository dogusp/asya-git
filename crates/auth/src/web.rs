//! Requests of the sign-in: HTTPS only, no redirects, limits on time and size, and errors without anything secret in them.

use std::{
    error::Error,
    io,
    sync::Arc,
    time::{Duration, SystemTime},
};

use hyper::body::Bytes;
use reqwest::{
    Client, RequestBuilder,
    header::{ACCEPT, CONTENT_TYPE, HeaderMap, RETRY_AFTER},
    redirect::Policy,
};
use secrecy::zeroize::Zeroizing;
use serde::de::DeserializeOwned;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio_util::task::TaskTracker;
use url::{Url, form_urlencoded};

use crate::{AuthError, Server, Token, server::Addresses};

/// To reach a server at all.
const CONNECT: Duration = Duration::from_secs(15);
/// For one request with its whole answer.
const WHOLE: Duration = Duration::from_secs(30);
/// For a sign-in that is ending to make room for the next.
const TURN: Duration = Duration::from_millis(500);
/// The most of an answer that is read. The longest, a page of users, has some ten kilobytes.
const LARGEST: usize = 1024 * 1024;
/// Room for an answer whose length nobody told.
const USUAL: usize = 16 * 1024;
/// A server that asks for more patience than this is taken to have asked for this.
const LONGEST_WAIT: Duration = Duration::from_hours(24);

/// The way to the servers. Cheap to clone; there is one in the app, and its clones share what goes on.
#[derive(Debug, Clone)]
pub struct Web {
    client: Client,
    second: Duration,
    /// Work that goes on when nobody waits for it: renewing, storing, taking back.
    tasks: TaskTracker,
    /// For the one sign-in that may wait for the browser.
    browser: Arc<Semaphore>,
    /// Empty but in tests: only `stand_in` fills it.
    stand_ins: Vec<(Server, String)>,
}

impl Web {
    /// The way to the real ones.
    ///
    /// # Errors
    /// If the system lets no secure connection be made.
    pub fn new() -> Result<Self, AuthError> {
        Self::with(settings().https_only(true))
    }

    fn with(settings: reqwest::ClientBuilder) -> Result<Self, AuthError> {
        let client = settings.build().map_err(|_| AuthError::NoTls)?;
        Ok(Self {
            client,
            second: Duration::from_secs(1),
            tasks: TaskTracker::new(),
            browser: Arc::new(Semaphore::new(1)),
            stand_ins: Vec::new(),
        })
    }

    /// For tests: `address`, a plain `http://127.0.0.1:…`, stands in for each of these servers and its API, and every waiting second lasts
    /// `second`. No other server is reached.
    ///
    /// # Errors
    /// If the system lets no connection be made.
    #[cfg(feature = "test-endpoints")]
    pub fn stand_in(servers: impl IntoIterator<Item = Server>, address: &str, second: Duration) -> Result<Self, AuthError> {
        let web = Self::with(settings().no_proxy())?;
        let stand_ins = servers.into_iter().map(|server| (server, address.to_owned())).collect();
        Ok(Self { second, stand_ins, ..web })
    }

    /// So many seconds of waiting.
    pub(crate) fn seconds(&self, count: u64) -> Duration {
        self.second.saturating_mul(u32::try_from(count).unwrap_or(u32::MAX))
    }

    pub(crate) fn tasks(&self) -> &TaskTracker {
        &self.tasks
    }

    /// The right to wait for the browser, until it is dropped. A sign-in that was stopped a moment ago may still hold it.
    pub(crate) async fn turn(&self) -> Result<OwnedSemaphorePermit, AuthError> {
        match tokio::time::timeout(TURN, Arc::clone(&self.browser).acquire_owned()).await {
            Ok(Ok(turn)) => Ok(turn),
            _ => Err(AuthError::AnotherSignIn),
        }
    }

    pub(crate) fn addresses(&self, server: &Server) -> Addresses {
        let addresses = server.addresses();
        match self.stand_ins.iter().find(|(known, _)| known == server) {
            Some((_, address)) => addresses.at(address),
            None => addresses,
        }
    }

    /// The port for the browser's answer: the registered one, or any for stand-ins, so that tests run beside each other.
    pub(crate) fn callback_port(&self) -> u16 {
        if self.stand_ins.is_empty() { crate::CALLBACK_PORT } else { 0 }
    }

    /// Whether anything may be sent there at all.
    fn check(&self, address: &str) -> Result<Url, AuthError> {
        let url = Url::parse(address).map_err(|_| AuthError::Unexpected("an address that can't be read"))?;
        if !self.stand_ins.is_empty() {
            return if url.scheme() == "http" && url.host_str() == Some("127.0.0.1") { Ok(url) } else { Err(AuthError::Offline) };
        }
        if url.scheme() == "https" { Ok(url) } else { Err(AuthError::Unexpected("an address without https")) }
    }

    /// Sends a form. `basic` is the application's id and secret, where they go into the header.
    pub(crate) async fn post_form(&self, address: &str, basic: Option<(&str, &str)>, fields: &[(&str, &str)]) -> Result<Answer, AuthError> {
        // Codes and tokens are in it. It has room for everything encoded, so it never moves and leaves a copy, and is wiped when it was sent.
        let room: usize = fields.iter().map(|(name, value)| 3 * (name.len() + value.len()) + 2).sum();
        let body = Zeroizing::new(form_urlencoded::Serializer::new(String::with_capacity(room)).extend_pairs(fields).finish());
        let mut request = self
            .client
            .post(self.check(address)?)
            .header(ACCEPT, "application/json")
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(Bytes::from_owner(body));
        if let Some((id, secret)) = basic {
            request = request.basic_auth(id, Some(secret));
        }
        send(request).await
    }

    /// Asks an API with a token.
    pub(crate) async fn get(&self, addresses: &Addresses, address: &str, token: &Token) -> Result<Answer, AuthError> {
        let url = self.check(address)?;
        if !addresses.is_api(&url) {
            return Err(AuthError::NotItsServer);
        }
        send(self.client.get(url).header(ACCEPT, "application/json").bearer_auth(token.expose())).await
    }
}

fn settings() -> reqwest::ClientBuilder {
    Client::builder()
        // GitHub refuses requests without a name.
        .user_agent(concat!("asya-for-git/", env!("CARGO_PKG_VERSION")))
        // A redirect would carry a code or token to an address nobody checked.
        .redirect(Policy::none())
        .referer(false)
        .connect_timeout(CONNECT)
        .timeout(WHOLE)
}

/// An answer, read to its end.
pub(crate) struct Answer {
    pub(crate) status: u16,
    pub(crate) headers: HeaderMap,
    body: Zeroizing<Vec<u8>>,
}

impl Answer {
    pub(crate) fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// The body, if it is JSON of this kind. Nothing of it is in the error.
    pub(crate) fn json<T: DeserializeOwned>(&self) -> Option<T> {
        serde_json::from_slice(&self.body).ok()
    }

    /// The error of a server that is in trouble or asks for patience, whatever was asked.
    pub(crate) fn trouble(&self) -> Option<AuthError> {
        let wait = self.headers.get(RETRY_AFTER).and_then(|value| value.to_str().ok()).and_then(|value| patience(value, SystemTime::now()));
        // GitHub tells its limits with 403 as well.
        let used_up = self.headers.get("x-ratelimit-remaining").is_some_and(|left| left == "0");
        match self.status {
            429 => Some(AuthError::Wait(wait)),
            403 | 503 if wait.is_some() => Some(AuthError::Wait(wait)),
            403 if used_up => Some(AuthError::Wait(None)),
            300..400 => Some(AuthError::Unexpected("it sends us to another address")),
            500.. => Some(AuthError::Trouble(self.status)),
            _ => None,
        }
    }
}

/// The value of `Retry-After`: seconds or a date.
fn patience(value: &str, now: SystemTime) -> Option<Duration> {
    let value = value.trim();
    let wait = if !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()) {
        value.parse().map_or(LONGEST_WAIT, Duration::from_secs)
    } else {
        httpdate::parse_http_date(value).ok()?.duration_since(now).unwrap_or(Duration::ZERO)
    };
    Some(wait.min(LONGEST_WAIT))
}

async fn send(request: RequestBuilder) -> Result<Answer, AuthError> {
    let mut response = request.send().await.map_err(|error| kind(&error))?;
    let (status, headers) = (response.status().as_u16(), response.headers().clone());
    let told = response.content_length().and_then(|length| usize::try_from(length).ok());
    let mut body = Zeroizing::new(Vec::with_capacity(told.unwrap_or(USUAL).min(LARGEST)));
    while let Some(piece) = response.chunk().await.map_err(|error| kind(&error))? {
        if body.len() + piece.len() > LARGEST {
            return Err(AuthError::Unexpected("far too long an answer"));
        }
        if body.len() + piece.len() > body.capacity() {
            // Growing by itself it would leave what it had behind, tokens and all.
            let mut larger = Zeroizing::new(Vec::with_capacity((2 * body.capacity()).max(body.len() + piece.len())));
            larger.extend_from_slice(&body);
            body = larger;
        }
        body.extend_from_slice(&piece);
    }
    Ok(Answer { status, headers, body })
}

/// What an error of the connection means for the user. The error itself goes no further.
fn kind(error: &reqwest::Error) -> AuthError {
    if error.is_builder() {
        return AuthError::Unexpected("a request that can't be made");
    }
    if error.is_connect() && error.source().is_some_and(is_not_secure) { AuthError::Certificate } else { AuthError::Offline }
}

/// Whether TLS is why there is no connection. tokio-rustls hands on what rustls says, a certificate or a handshake that is not good, as
/// `InvalidData`; hyper-rustls wraps that once more.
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

    fn answer(status: u16, headers: &[(&'static str, &str)]) -> Answer {
        let mut map = HeaderMap::new();
        for (name, value) in headers {
            map.insert(*name, value.parse().unwrap());
        }
        Answer { status, headers: map, body: Zeroizing::new(b"{}".to_vec()) }
    }

    #[test]
    fn patience_is_seconds_or_a_date() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
        for (value, wait) in [
            ("10", Some(10)),
            (" 0 ", Some(0)),
            // A billion and ten seconds after 1970.
            ("Sun, 09 Sep 2001 01:46:50 GMT", Some(10)),
            ("Sun, 09 Sep 2001 01:40:00 GMT", Some(0)),
            ("99999999999999999999999", Some(86_400)),
            ("Fri, 09 Sep 2101 01:46:50 GMT", Some(86_400)),
            ("", None),
            ("-1", None),
            ("soon", None),
        ] {
            assert_eq!(patience(value, now), wait.map(Duration::from_secs), "{value:?}");
        }
    }

    #[test]
    fn trouble_is_told_apart() {
        assert_eq!(answer(200, &[]).trouble(), None);
        assert_eq!(answer(400, &[]).trouble(), None);
        assert_eq!(answer(403, &[]).trouble(), None);
        assert_eq!(answer(403, &[("retry-after", "5")]).trouble(), Some(AuthError::Wait(Some(Duration::from_secs(5)))));
        assert_eq!(answer(403, &[("x-ratelimit-remaining", "0")]).trouble(), Some(AuthError::Wait(None)));
        assert_eq!(answer(429, &[]).trouble(), Some(AuthError::Wait(None)));
        assert_eq!(answer(503, &[]).trouble(), Some(AuthError::Trouble(503)));
        assert_eq!(answer(503, &[("retry-after", "5")]).trouble(), Some(AuthError::Wait(Some(Duration::from_secs(5)))));
        assert!(matches!(answer(302, &[]).trouble(), Some(AuthError::Unexpected(_))));
    }

    #[test]
    fn trouble_with_tls_is_found_however_deep_it_lies() {
        let rustls = || io::Error::new(io::ErrorKind::InvalidData, "invalid peer certificate: UnknownIssuer");
        assert!(is_not_secure(&rustls()));
        assert!(is_not_secure(&io::Error::other(rustls())));
        assert!(is_not_secure(&io::Error::other(io::Error::other(rustls()))));
        assert!(!is_not_secure(&io::Error::other("no route")));
        assert!(!is_not_secure(&io::Error::other(io::Error::from(io::ErrorKind::ConnectionRefused))));
    }

    #[tokio::test]
    async fn a_certificate_nobody_trusts_is_told_as_that() {
        use tokio_rustls::{TlsAcceptor, rustls};

        let own = rcgen::generate_simple_self_signed(["127.0.0.1".to_owned()]).unwrap();
        let settings = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![own.cert.der().clone()], own.signing_key.into())
            .unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("https://{}/oauth/token", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            // The other side breaks it off.
            let _ = TlsAcceptor::from(Arc::new(settings)).accept(stream).await;
        });
        let web = Web::with(super::settings().https_only(true).no_proxy()).unwrap();
        assert_eq!(web.post_form(&address, None, &[("code", "secret")]).await.err(), Some(AuthError::Certificate));
    }

    #[tokio::test]
    async fn plain_http_is_refused_before_anything_is_sent() {
        let web = Web::new().unwrap();
        let error = web.post_form("http://127.0.0.1:9/token", None, &[("code", "secret")]).await.err().unwrap();
        assert_eq!(error, AuthError::Unexpected("an address without https"));
    }
}
