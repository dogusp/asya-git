//! `AtService`: where the open repository is, and the pull request of its branch. What is decided is in `at_service.rs`.

use core::pin::Pin;

use asya_for_git_core::{Event, Part, Repo};
use asya_for_git_model::{Failure, PullRequest, ServiceKind};
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;

use crate::{
    asking::Asking,
    at_service::{self, Spot},
    desk::{self, News},
    open, possible,
};

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        /// Text.
        type QString = cxx_qt_lib::QString;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_singleton]
        #[qproperty(QString, name, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, pull_word, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, pull, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, into, READ, NOTIFY = shown_changed)]
        type AtService = super::AtServiceRust;

        /// Something of it is another than before.
        #[qsignal]
        fn shown_changed(self: Pin<&mut AtService>);
    }

    impl cxx_qt::Threading for AtService {}
    impl cxx_qt::Initialize for AtService {}
}

/// Behind [`qobject::AtService`].
#[derive(Default)]
pub struct AtServiceRust {
    /// "GitHub"; empty without a sign-in there.
    name: QString,
    /// "pull request", or as the service calls it.
    pull_word: QString,
    /// "#12 Longer bow"; empty while none is known.
    pull: QString,
    /// The branch a new one would go into.
    into: QString,
    /// What was asked for last.
    spot: Option<Spot>,
    asking: Asking,
}

async fn find(repo: Repo) -> Result<Option<PullRequest>, Failure> {
    repo.pull_request_here().await
}

impl qobject::AtService {
    /// Asks for the pull request if it can be another one, or `anew`.
    fn look_again(mut self: Pin<&mut Self>, anew: bool) {
        let repo = open::repo();
        let spot = repo.as_ref().and_then(at_service::spot);
        if anew || spot != self.spot {
            self.as_mut().rust_mut().spot.clone_from(&spot);
            self.as_mut().rust_mut().asking.forget();
            if let (Some(repo), Some(spot)) = (repo, spot) {
                let thread = self.qt_thread();
                self.as_mut().rust_mut().asking.ask(thread, find(repo), move |object, found| match found {
                    Ok(request) => {
                        at_service::keep(spot, request);
                        object.draw();
                    }
                    // What was known stays. The command itself asks again, and says what is wrong.
                    Err(failure) => tracing::debug!(%failure, "the pull request of the branch is not known"),
                });
            }
        }
        self.draw();
    }

    fn draw(mut self: Pin<&mut Self>) {
        let repo = open::repo();
        let service = repo.as_ref().and_then(Repo::account).map(|account| account.service);
        let request = repo.as_ref().filter(|_| self.spot.is_some()).and_then(at_service::here);
        let into = repo.as_ref().and_then(at_service::into).map(|branch| branch.to_string()).unwrap_or_default();
        {
            let mut object = self.as_mut().rust_mut();
            object.name = QString::from(service.map(ServiceKind::name).unwrap_or_default());
            object.pull_word = QString::from(service.map(|service| service.words().pull_request).unwrap_or_default());
            object.pull =
                QString::from(&service.zip(request).map(|(service, request)| at_service::named(service, &request)).unwrap_or_default());
            object.into = QString::from(&into);
        }
        // The command has its name from it.
        possible::look_again();
        self.shown_changed();
    }
}

impl cxx_qt::Initialize for qobject::AtService {
    fn initialize(self: Pin<&mut Self>) {
        desk::news().listen(self.qt_thread(), |object, news| {
            if news == News::Repository {
                object.look_again(false);
            }
        });
        open::events().listen(self.qt_thread(), |object, event| match event {
            Event::Changed(id, part) if open::is_open(id) => object.look_again(part == Part::Service),
            Event::Accounts => object.look_again(true),
            _ => {}
        });
        self.look_again(false);
    }
}
