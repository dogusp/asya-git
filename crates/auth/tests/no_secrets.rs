//! Nothing secret comes out in what a program can print: the log at its most talkative, `Debug`, and errors. A file of its own, as the log belongs
//! to the whole program.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod common;

use std::{
    io,
    sync::{Arc, Mutex},
};

use asya_for_git_auth::SignIn;
use asya_for_git_model::RemoteAddress;
use common::{CLIENT_SECRET, Service, allow, ok, query, refusal, tokens};
use tracing_subscriber::{filter::filter_fn, fmt::MakeWriter, layer::SubscriberExt as _, util::SubscriberInitExt as _};

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl io::Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for Log {
    type Writer = Self;

    fn make_writer(&'a self) -> Self {
        self.clone()
    }
}

#[tokio::test]
async fn no_secret_is_printed() {
    let log = Log::default();
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(log.clone())
        .finish()
        // The stand-in writes down what it is asked, and is no part of the app.
        .with(filter_fn(|line| !line.target().starts_with("wiremock")))
        .init();
    let mut printed = String::new();
    let mut secrets =
        ["first-access", "first-refresh", "second-access", "second-refresh", "made-up-code", "made-up-device-code", CLIENT_SECRET]
            .map(str::to_owned)
            .to_vec();

    for service in [Service::github().await, Service::gitlab().await, Service::bitbucket().await, Service::data_center().await] {
        let (accounts, _, id) = service.accounts(Some(0)).await;
        service.once("POST", service.token_path(), ok(&tokens("second", Some(0)))).await;
        let remote = RemoteAddress::parse(&format!("https://{}/o/r.git", id.host)).unwrap();
        let pass = accounts.for_git(&id, &remote).await.unwrap();
        service.once("POST", service.token_path(), refusal(400, "invalid_grant")).await;
        let error = accounts.for_git(&id, &remote).await.unwrap_err();
        let client = service.client();
        printed += &format!("{accounts:?} {pass:?} {:?} {error} {error:?} {client:?} {:?}", pass.token(), pass.authorization());
        printed += &format!("{:?} {:?}", accounts.sign_out(&id).await, service.web);

        let sign_in = SignIn::start(&service.web, &service.server, &client).await.unwrap();
        let asked = query(sign_in.address());
        secrets.extend(asked.get("state").cloned());
        printed += &format!("{sign_in:?}");
        service.once("POST", service.token_path(), ok(&tokens("first", Some(7200)))).await;
        if asked.contains_key("state") {
            // The browser of this test writes to the same log, and it is no part of the app: its address has code and state in it.
            let _quiet = tracing::subscriber::set_default(tracing::subscriber::NoSubscriber::default());
            allow(sign_in.address()).await;
        }
        printed += &format!("{:?}", sign_in.finish().await.unwrap());
    }

    let log = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    // One line of reqwest's, which writes with the crate `log`, and so do rustls and others.
    assert!(log.contains("starting new connection"), "the log is not listening");
    for secret in secrets {
        assert!(!printed.contains(&secret), "{secret} is in {printed}");
        // Only the line, as the log is long.
        assert_eq!(log.lines().find(|line| line.contains(&secret)), None, "{secret} is in the log");
    }
}
