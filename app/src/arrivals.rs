//! What the app was started for, by the first start or by a later one that handed over: a folder or an address. It waits here until somebody can
//! open it.

use std::sync::{Mutex, PoisonError};

use asya_for_git_system::single::{Arrived, BadRequest, Instance, Request};
use tokio::sync::oneshot;

use crate::{
    desk::{self, News},
    notices::{self, Banner, Kind},
};

/// More than this were not started by one user on purpose.
const WAITING: usize = 16;

type Opener = Box<dyn Fn(Request) + Send>;

#[derive(Default)]
struct Arrivals {
    waiting: Vec<Request>,
    opener: Option<Opener>,
}

static ARRIVALS: Mutex<Arrivals> = Mutex::new(Arrivals { waiting: Vec::new(), opener: None });

/// `opener` gets every folder and address from now on, those that wait already first. It must not wait for anything. They come from outside: an
/// address is checked again by whoever opens it, and nothing is cloned without the user's word.
pub fn open_with(opener: impl Fn(Request) + Send + 'static) {
    ARRIVALS.lock().unwrap_or_else(PoisonError::into_inner).open_with(Box::new(opener));
}

pub(crate) fn take(request: Request) {
    ARRIVALS.lock().unwrap_or_else(PoisonError::into_inner).take(request);
}

/// An address from the system, as a Mac hands them over.
pub(crate) fn take_address(address: &str) {
    match Request::from_address(address) {
        Ok(request) => {
            take(request);
            desk::news().tell(&News::Front(None));
        }
        Err(error) => refuse(error),
    }
}

/// Says that it can't be opened. The text itself is not repeated: anybody can have written it.
pub(crate) fn refuse(error: BadRequest) {
    tracing::warn!(%error, "not opened");
    notices::show(Banner::new(Kind::Warning, sentence(error)));
}

/// What was wrong, for the user.
pub(crate) const fn sentence(error: BadRequest) -> &'static str {
    match error {
        BadRequest::Arguments => "Asya for Git was started with something it does not know. It opens one folder or one address at a time.",
        BadRequest::Address => "Asya for Git was started with an address it can't open. It opens addresses that begin with https.",
        BadRequest::Folder => "Asya for Git was started with a folder it can't open.",
    }
}

/// Takes what later starts hand over, until the window is gone: `closed` is sent or dropped then. The instance comes back and is the first until it is
/// dropped, but takes nothing more, so that a start during the end waits for it and has its window.
pub(crate) async fn follow(mut instance: Instance, mut closed: oneshot::Receiver<()>) -> Instance {
    loop {
        let Arrived { request, activation } = tokio::select! {
            arrived = instance.next() => match arrived {
                Some(arrived) => arrived,
                None => break,
            },
            _ = &mut closed => break,
        };
        take(request);
        desk::news().tell(&News::Front(activation));
    }
    instance.stop_taking();
    if instance.next().await.is_some() {
        tracing::warn!("a start came in the moment the window closed");
    }
    instance
}

impl Arrivals {
    fn open_with(&mut self, opener: Opener) {
        self.waiting.drain(..).for_each(&opener);
        self.opener = Some(opener);
    }

    fn take(&mut self, request: Request) {
        // To come to the front is the window's own matter.
        if request == Request::Show {
            return;
        }
        match &self.opener {
            Some(opener) => opener(request),
            None if self.waiting.len() < WAITING => self.waiting.push(request),
            None => tracing::warn!("too much to open at once"),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    #[test]
    fn what_comes_early_waits() {
        let mut arrivals = Arrivals::default();
        let request = |name: &str| Request::OpenAddress(format!("https://example.org/{name}"));
        arrivals.take(request("a"));
        arrivals.take(Request::Show);
        arrivals.take(request("b"));
        let (sender, opened) = mpsc::channel();
        arrivals.open_with(Box::new(move |request| sender.send(request).unwrap()));
        arrivals.take(request("c"));
        assert_eq!(opened.try_iter().collect::<Vec<_>>(), [request("a"), request("b"), request("c")]);
    }

    #[test]
    fn what_is_wrong_is_said_in_whole_sentences() {
        for error in [BadRequest::Arguments, BadRequest::Address, BadRequest::Folder] {
            assert!(sentence(error).starts_with("Asya for Git was started with ") && sentence(error).ends_with('.'));
        }
    }

    #[test]
    fn it_does_not_pile_up() {
        let mut arrivals = Arrivals::default();
        for number in 0..100 {
            arrivals.take(Request::OpenFolder(format!("/{number}").into()));
        }
        assert_eq!(arrivals.waiting.len(), WAITING);
    }
}
