//! Nothing secret stands in the log at its most talkative, nor in `Debug`. A file of its own, as the log belongs to the whole program.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod common;

use std::{
    io,
    sync::{Arc, Mutex},
};

use asya_for_git_helper::{Answer, Desk, KEY};
use common::{SSH, account, program, question, sign_in, start};
use secrecy::ExposeSecret as _;
use tracing_subscriber::fmt::MakeWriter;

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
    tracing_subscriber::fmt().with_max_level(tracing::Level::TRACE).with_ansi(false).with_writer(log.clone()).init();
    let desk = Desk::open().unwrap();
    let mut run = desk.run(Some(account("git.example")), Vec::new(), SSH).unwrap();

    let asking = start(program(&run, "get"), "protocol=https\nhost=git.example\n\n");
    let asked = question(&mut run).await;
    let answer = sign_in("our-t0k");
    let mut printed = format!("{asked:?} {answer:?}");
    asked.answer(answer).unwrap();
    assert!(asking.await.unwrap().stdout.contains("our-t0k"));

    let asking = start(program(&run, "git@git.example's password: "), "");
    let asked = question(&mut run).await;
    let answer = Answer::Text("typed-secret".into());
    printed += &format!("{asked:?} {answer:?} {desk:?} {run:?}");
    asked.answer(answer).unwrap();
    assert!(asking.await.unwrap().stdout.contains("typed-secret"));

    // One line of ours, so that it is known that somebody listens.
    let mut wrong = program(&run, "get");
    wrong.env(KEY, "wrong-key");
    start(wrong, "protocol=https\nhost=git.example\n\n").await.unwrap();
    let log = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    assert!(log.contains("was not heard to its end"), "the log is not listening: {log}");
    for secret in ["our-t0k", "typed-secret", "wrong-key", run.key().expose_secret()] {
        assert!(!log.contains(secret) && !printed.contains(secret), "{secret}");
    }
}
