//! Waits on this computer for the answer the browser brings back (RFC 8252 §7.3).
//!
//! On `127.0.0.1` only. It takes one answer with the right `state`; anything else, such as the browser's question for an icon or another program
//! looking at the port, gets a page that says nothing and changes nothing. Dropping it closes the port.

use std::{
    collections::VecDeque,
    convert::Infallible,
    io,
    net::{Ipv4Addr, SocketAddr},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use http_body_util::Full;
use hyper::{
    Method, Request, Response, StatusCode,
    body::Bytes,
    header::{self, HeaderValue},
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::{
    net::TcpListener,
    sync::oneshot,
    task::{AbortHandle, JoinSet},
    time::Instant,
};
use tokio_util::sync::{CancellationToken, DropGuard};

use crate::{
    AuthError,
    answer::{self, Answer, Expected, Ignored},
};

/// A browser opens a few. With more, the oldest goes, so that a program that opens many and says nothing can't keep the browser out.
const CONNECTIONS: usize = 32;
/// For the head of a request.
const HEAD: Duration = Duration::from_secs(10);
/// For a whole connection.
const WHOLE: Duration = Duration::from_secs(30);
/// The most of a request that is read.
const LARGEST: usize = 16 * 1024;
/// How long a taken port is tried again: our own listener of a moment ago may still be closing.
const TAKEN: Duration = Duration::from_secs(2);
/// For the last page, once the answer is here.
const GRACE: Duration = Duration::from_secs(2);

/// A whole page: no script, no link, nothing to load.
macro_rules! page {
    ($title:literal, $text:literal) => {
        concat!(
            "<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">",
            "<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">",
            "<meta name=\"color-scheme\" content=\"light dark\"><title>",
            $title,
            " - Asya for Git</title><style>body{font-family:sans-serif;max-width:32rem;margin:15vh auto;padding:0 1.5rem;line-height:1.5}",
            "h1{font-size:1.5rem;font-weight:600}</style></head><body><h1>",
            $title,
            "</h1><p>",
            $text,
            "</p></body></html>\n"
        )
    };
}

const PAGE_DONE: &str = page!("Back to Asya for Git", "The app has the answer and goes on there. You can close this tab.");
const PAGE_REFUSED: &str = page!("Not signed in", "Nothing was changed. You can close this tab and try again in Asya for Git.");
const PAGE_OTHER: &str = page!("Nothing here", "This address only takes the answer to a sign-in that was started in Asya for Git.");

const POLICY: &str = "default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// Waits for one answer.
pub(crate) struct Listener {
    port: u16,
    path: String,
    answer: oneshot::Receiver<Answer>,
    _open: DropGuard,
}

struct Shared {
    expected: Expected,
    /// `127.0.0.1:<port>`: what the browser calls us.
    name: String,
    answer: Mutex<Option<oneshot::Sender<Answer>>>,
}

impl Listener {
    /// Opens the port; 0 is any free one.
    pub(crate) async fn open(port: u16, expected: Expected) -> Result<Self, AuthError> {
        let failed = |error: io::Error| match error.kind() {
            io::ErrorKind::AddrInUse => AuthError::PortTaken(port),
            kind => AuthError::NoListener(kind),
        };
        let patience = Instant::now() + TAKEN;
        let listener = loop {
            match TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port))).await {
                Err(error) if error.kind() == io::ErrorKind::AddrInUse && Instant::now() < patience => {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                bound => break bound.map_err(failed)?,
            }
        };
        let port = listener.local_addr().map_err(failed)?.port();
        let (sender, answer) = oneshot::channel();
        let path = expected.path.clone();
        let shared = Shared { expected, name: format!("127.0.0.1:{port}"), answer: Mutex::new(Some(sender)) };
        let stop = CancellationToken::new();
        tokio::spawn(serve(listener, Arc::new(shared), stop.clone()));
        Ok(Self { port, path, answer, _open: stop.drop_guard() })
    }

    /// Where the browser is to come back to.
    pub(crate) fn address(&self) -> String {
        format!("http://127.0.0.1:{}{}", self.port, self.path)
    }

    /// The answer, whenever it comes.
    pub(crate) async fn answer(mut self) -> Result<Answer, AuthError> {
        (&mut self.answer).await.map_err(|_| AuthError::NoListener(io::ErrorKind::BrokenPipe))
    }
}

async fn serve(listener: TcpListener, shared: Arc<Shared>, stop: CancellationToken) {
    let mut connections = JoinSet::new();
    let mut open: VecDeque<AbortHandle> = VecDeque::new();
    loop {
        let accepted = tokio::select! {
            biased;
            () = stop.cancelled() => break,
            Some(_) = connections.join_next(), if !connections.is_empty() => continue,
            accepted = listener.accept() => accepted,
        };
        let stream = match accepted {
            Ok((stream, _)) => stream,
            Err(error) => {
                // Too many open files and the like pass.
                tracing::warn!(kind = %error.kind(), "a connection of the browser could not be taken");
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            }
        };
        open.retain(|connection| !connection.is_finished());
        if open.len() >= CONNECTIONS
            && let Some(oldest) = open.pop_front()
        {
            oldest.abort();
        }
        let shared = Arc::clone(&shared);
        open.push_back(connections.spawn(async move {
            let service = service_fn(move |request| {
                let page = respond(&shared, &request);
                async move { Ok::<_, Infallible>(page) }
            });
            let connection = http1::Builder::new()
                .timer(TokioTimer::new())
                .header_read_timeout(HEAD)
                .max_buf_size(LARGEST)
                .keep_alive(false)
                .serve_connection(TokioIo::new(stream), service);
            // One that breaks off is no matter to the sign-in.
            let _ = tokio::time::timeout(WHOLE, connection).await;
        }));
    }
    drop(listener);
    let last = async { while connections.join_next().await.is_some() {} };
    let _ = tokio::time::timeout(GRACE, last).await;
}

fn respond<B>(shared: &Shared, request: &Request<B>) -> Response<Full<Bytes>> {
    if request.method() != Method::GET {
        return page(StatusCode::METHOD_NOT_ALLOWED, PAGE_OTHER);
    }
    // A page of a stranger whose name was turned to 127.0.0.1 calls us by that name.
    if request.headers().get(header::HOST).is_none_or(|host| host != shared.name.as_str()) {
        return page(StatusCode::BAD_REQUEST, PAGE_OTHER);
    }
    match answer::read(request.uri().path(), request.uri().query(), &shared.expected) {
        Ok(answer) => {
            let text = if matches!(answer, Answer::Code(_)) { PAGE_DONE } else { PAGE_REFUSED };
            let Some(sender) = shared.answer.lock().unwrap_or_else(PoisonError::into_inner).take() else {
                // The browser asked again, or the tab was loaded anew.
                return page(StatusCode::OK, PAGE_DONE);
            };
            // Nobody waits any more if the sign-in was stopped a moment ago.
            let _ = sender.send(answer);
            page(StatusCode::OK, text)
        }
        Err(Ignored::OtherPath) => page(StatusCode::NOT_FOUND, PAGE_OTHER),
        Err(Ignored::NotOurs | Ignored::Unreadable) => page(StatusCode::BAD_REQUEST, PAGE_OTHER),
    }
}

fn page(status: StatusCode, text: &'static str) -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::new(Bytes::from_static(text.as_bytes())));
    *response.status_mut() = status;
    let headers = response.headers_mut();
    for (name, value) in [
        (header::CONTENT_TYPE, "text/html; charset=utf-8"),
        (header::CONTENT_SECURITY_POLICY, POLICY),
        (header::CACHE_CONTROL, "no-store"),
        // The address has the code in it.
        (header::REFERRER_POLICY, "no-referrer"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::X_FRAME_OPTIONS, "DENY"),
        (header::CONNECTION, "close"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    response
}

#[cfg(test)]
mod tests {
    use tokio::{
        io::{AsyncReadExt as _, AsyncWriteExt as _},
        net::TcpStream,
    };

    use super::*;
    use crate::pkce::State;

    fn expected() -> Expected {
        Expected { path: "/callback".to_owned(), state: State::of("s"), issuer: "https://git.example".to_owned() }
    }

    async fn say(port: u16, text: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        // The server may close on a request that is too long before all of it is written.
        let _ = stream.write_all(text.as_bytes()).await;
        let mut answer = Vec::new();
        // What we close on is closed hard when not everything was read, so an error at the end is no failure.
        let _ = stream.read_to_end(&mut answer).await;
        String::from_utf8(answer).unwrap()
    }

    fn get(port: u16, target: &str) -> String {
        format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n")
    }

    #[tokio::test]
    async fn only_the_right_answer_counts_and_only_once() {
        let listener = Listener::open(0, expected()).await.unwrap();
        let port = listener.port;
        assert_eq!(listener.address(), format!("http://127.0.0.1:{port}/callback"));
        for (request, status) in [
            (get(port, "/favicon.ico"), "404"),
            (get(port, "/callback?code=evil&state=x"), "400"),
            (get(port, "/callback?code=one&code=two&state=s"), "400"),
            (format!("POST /callback?code=evil&state=s HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: 0\r\n\r\n"), "405"),
            (format!("GET /callback?code=evil&state=s HTTP/1.1\r\nHost: evil.example:{port}\r\n\r\n"), "400"),
            ("GET /callback?code=evil&state=s HTTP/1.1\r\n\r\n".to_owned(), "400"),
            ("\u{16}\u{3}\u{1} this is no HTTP\r\n\r\n".to_owned(), "400"),
        ] {
            let answer = say(port, &request).await;
            assert!(answer.starts_with(&format!("HTTP/1.1 {status}")), "{request:?}: {answer}");
            assert!(!answer.contains("evil"), "{answer}");
        }
        let page = say(port, &get(port, "/callback?code=good&state=s")).await;
        assert!(page.starts_with("HTTP/1.1 200"), "{page}");
        for part in [
            "content-security-policy: default-src 'none'",
            "cache-control: no-store",
            "referrer-policy: no-referrer",
            "x-content-type-options: nosniff",
            "x-frame-options: DENY",
        ] {
            assert!(page.contains(part), "{part}: {page}");
        }
        assert!(!page.contains("good"));
        assert!(say(port, &get(port, "/callback?code=late&state=s")).await.starts_with("HTTP/1.1 200"));
        let Answer::Code(code) = listener.answer().await.unwrap() else { panic!("a code was sent") };
        assert_eq!(secrecy::ExposeSecret::expose_secret(&code), "good");
    }

    #[tokio::test]
    async fn a_taken_port_is_told() {
        let one = Listener::open(0, expected()).await.unwrap();
        assert_eq!(Listener::open(one.port, expected()).await.err(), Some(AuthError::PortTaken(one.port)));
    }

    #[tokio::test]
    async fn a_port_that_is_just_closing_is_waited_for() {
        let one = Listener::open(0, expected()).await.unwrap();
        let port = one.port;
        let closing = async {
            tokio::time::sleep(Duration::from_millis(200)).await;
            drop(one);
        };
        let (two, ()) = tokio::join!(Listener::open(port, expected()), closing);
        assert_eq!(two.unwrap().port, port);
    }

    #[tokio::test]
    async fn dropping_it_closes_the_port() {
        let listener = Listener::open(0, expected()).await.unwrap();
        let port = listener.port;
        drop(listener);
        let closed = async {
            while TcpStream::connect(("127.0.0.1", port)).await.is_ok() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(5), closed).await.expect("the port is still open");
    }

    #[tokio::test]
    async fn a_program_that_opens_many_does_not_keep_the_browser_out() {
        let listener = Listener::open(0, expected()).await.unwrap();
        let mut idle = Vec::new();
        for _ in 0..CONNECTIONS + 5 {
            idle.push(TcpStream::connect(("127.0.0.1", listener.port)).await.unwrap());
        }
        let page = say(listener.port, &get(listener.port, "/callback?error=access_denied&state=s")).await;
        assert!(page.contains("Not signed in"), "{page}");
        assert!(matches!(listener.answer().await, Ok(Answer::Refused(word)) if word == "access_denied"));
    }

    #[tokio::test]
    async fn a_request_that_never_ends_is_cut_off() {
        let listener = Listener::open(0, expected()).await.unwrap();
        let answer = say(listener.port, &format!("GET /callback?code={} HTTP/1.1\r\n", "a".repeat(LARGEST * 2))).await;
        assert!(!answer.starts_with("HTTP/1.1 200"), "{answer}");
    }
}
