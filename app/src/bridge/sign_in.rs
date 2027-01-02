//! `SignIn`: one sign-in, from the choice of a service to an account. Each place that shows one has its own; when it goes, the sign-in ends.

use core::pin::Pin;
use std::time::Duration;

use asya_for_git_core::{Client, Kept, Server, Stop};
use asya_for_git_model::{Account, AccountId, Failure, ServiceKind};
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;
use secrecy::SecretString;
use tokio::{sync::oneshot, time::timeout};

use crate::{
    desk, notices, open,
    signing::{self, View, Wrong},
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
        #[qproperty(QString, step, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, form, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, needs_secret, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, server, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, code, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, address, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, browser_open, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, problem, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, address_problem, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, id_problem, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, secret_problem, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, account, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, until_exit, READ, NOTIFY = shown_changed)]
        type SignIn = super::SignInRust;

        /// Something of it is another than before.
        #[qsignal]
        fn shown_changed(self: Pin<&mut SignIn>);

        /// Whether this build offers a sign-in at such a service: "github", "gitlab", "bitbucket", "bitbucket-data-center".
        #[qinvokable]
        fn offers(self: &SignIn, service: &QString) -> bool;

        /// Signs in at the public server of this service: "github", "gitlab", "bitbucket".
        #[qinvokable]
        fn begin(self: Pin<&mut SignIn>, service: &QString);

        /// Shows the form for a server of one's own: "github", "gitlab", "bitbucket-data-center".
        #[qinvokable]
        fn show_form(self: Pin<&mut SignIn>, service: &QString);

        /// Signs in at the server of the form. The secret is that of the application, never anybody's own.
        #[qinvokable]
        fn begin_own(self: Pin<&mut SignIn>, address: &QString, id: &QString, secret: &QString);

        /// Signs in once more for an account whose sign-in counts no longer.
        #[qinvokable]
        fn begin_again(self: Pin<&mut SignIn>, account: &QString);

        /// The last one once more.
        #[qinvokable]
        fn retry(self: Pin<&mut SignIn>);

        /// Opens the page of this sign-in in the browser, as often as it is wanted.
        #[qinvokable]
        fn open_browser(self: Pin<&mut SignIn>);

        /// Stops it, and goes one step back.
        #[qinvokable]
        fn back(self: Pin<&mut SignIn>);

        /// What is registered at the server of the form as the application's callback. Empty for none.
        #[qinvokable]
        fn callback(self: &SignIn, address: &QString) -> QString;
    }

    impl cxx_qt::Threading for SignIn {}
    impl cxx_qt::Initialize for SignIn {}
}

/// Which one.
#[derive(Clone)]
enum How {
    At(Server, Option<Client>),
    Again(AccountId),
}

/// Behind [`qobject::SignIn`].
#[derive(Default)]
pub struct SignInRust {
    view: View,
    wrong: Wrong,
    how: Option<How>,
    /// The number of the last one. What an older one has to say counts no more.
    turn: u64,
    stop: Option<Stop>,
    step: QString,
    form: QString,
    needs_secret: bool,
    server: QString,
    code: QString,
    address: QString,
    browser_open: bool,
    problem: QString,
    address_problem: QString,
    id_problem: QString,
    secret_problem: QString,
    account: QString,
    until_exit: bool,
}

impl SignInRust {
    /// Nothing of the one before counts any more.
    fn end(&mut self) -> u64 {
        if let Some(stop) = self.stop.take() {
            stop.stop();
        }
        self.turn += 1;
        self.turn
    }

    fn show(&mut self) {
        let View { step, form, server, code, address, is_open, problem, account, until_exit } = &self.view;
        self.step = QString::from(step.name());
        self.form = form.map(|kind| QString::from(signing::key_of(kind))).unwrap_or_default();
        self.needs_secret = *form == Some(ServiceKind::BitbucketDataCenter);
        self.server = QString::from(server);
        self.code = QString::from(code);
        self.address = QString::from(address);
        self.browser_open = *is_open;
        self.problem = QString::from(problem);
        self.account = QString::from(account);
        self.until_exit = *until_exit;
        self.address_problem = QString::from(&self.wrong.address);
        self.id_problem = QString::from(&self.wrong.id);
        self.secret_problem = QString::from(&self.wrong.secret);
    }
}

impl Drop for SignInRust {
    fn drop(&mut self) {
        self.end();
    }
}

/// One at a time: the one before may still be putting its things away.
static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

impl qobject::SignIn {
    fn change(mut self: Pin<&mut Self>, change: impl FnOnce(&mut SignInRust)) {
        {
            let mut object = self.as_mut().rust_mut();
            change(&mut object);
            object.show();
        }
        self.shown_changed();
    }

    #[expect(clippy::unused_self, reason = "QML calls it on the object")]
    fn offers(&self, service: &QString) -> bool {
        signing::kind(&service.to_string()).is_some_and(Client::is_offered)
    }

    fn begin(self: Pin<&mut Self>, service: &QString) {
        if let Some(server) = signing::kind(&service.to_string()).and_then(Server::public) {
            self.start(How::At(server, None));
        }
    }

    fn show_form(self: Pin<&mut Self>, service: &QString) {
        let kind = signing::kind(&service.to_string());
        self.change(|object| {
            object.end();
            object.wrong = Wrong::default();
            object.view = kind.map(View::form).unwrap_or_default();
        });
    }

    fn begin_own(self: Pin<&mut Self>, address: &QString, id: &QString, secret: &QString) {
        let Some(kind) = self.view.form else { return };
        let secret = SecretString::from(secret.to_string());
        match signing::own(kind, &address.to_string(), &id.to_string(), &secret) {
            Ok((server, client)) => self.start(How::At(server, Some(client))),
            Err(wrong) => self.change(|object| {
                object.view.problem.clear();
                object.wrong = wrong;
            }),
        }
    }

    fn begin_again(self: Pin<&mut Self>, account: &QString) {
        let state = desk::state();
        if let Some(id) = signing::account(&account.to_string(), state.accounts().iter().map(|saved| &saved.account.id)) {
            self.start(How::Again(id));
        }
    }

    fn retry(self: Pin<&mut Self>) {
        if let Some(how) = self.how.clone() {
            self.start(how);
        }
    }

    fn back(self: Pin<&mut Self>) {
        self.change(|object| {
            object.end();
            object.wrong = Wrong::default();
            object.view.goes_back();
        });
    }

    fn callback(&self, address: &QString) -> QString {
        self.view.form.map(|kind| QString::from(&signing::callback(kind, &address.to_string()))).unwrap_or_default()
    }

    fn start(mut self: Pin<&mut Self>, how: How) {
        let Some(core) = open::core() else { return };
        let server = match &how {
            How::At(server, _) => server.host().as_str().to_owned(),
            How::Again(id) => id.host.as_str().to_owned(),
        };
        let asked = how.clone();
        self.as_mut().change(move |object| {
            object.end();
            object.wrong = Wrong::default();
            object.view.starts(&server);
            object.how = Some(asked);
        });
        let turn = self.turn;
        let thread = self.qt_thread();
        desk::spawn(async move {
            // After a while the core says itself that another one waits.
            let _one = timeout(Duration::from_secs(5), ONE.lock()).await.ok();
            let begun = match how {
                How::At(server, client) => core.sign_in(server, client).await,
                How::Again(id) => core.sign_in_again(&id).await,
            };
            let sign_in = match begun {
                Ok(sign_in) => sign_in,
                Err(failure) => {
                    // If the object is gone, nobody asks any more.
                    let _ = thread.queue(move |object| object.ended(turn, Err(failure)));
                    return;
                }
            };
            // Dropped before it is waited for, it has ended.
            let begins = (sign_in.stopper(), sign_in.address(), sign_in.code());
            if is_wanted(&thread, turn, begins).await {
                let answer = sign_in.finish().await;
                let _ = thread.queue(move |object| object.ended(turn, answer));
            }
        });
    }

    /// The user's turn. False if this one is not wanted any more.
    fn begun(mut self: Pin<&mut Self>, turn: u64, stop: Stop, address: String, code: Option<(String, String)>) -> bool {
        if self.turn != turn {
            return false;
        }
        let has_code = code.is_some();
        self.as_mut().change(|object| {
            object.stop = Some(stop);
            object.view.begins(address, code);
        });
        // A code has to be seen first.
        if !has_code {
            self.open_browser();
        }
        true
    }

    fn open_browser(self: Pin<&mut Self>) {
        let (Some(core), false) = (open::core(), self.view.address.is_empty()) else { return };
        let (address, turn, thread) = (self.view.address.clone(), self.turn, self.qt_thread());
        desk::spawn(async move {
            let answer = core.open_page(&address, None).await;
            let _ = thread.queue(move |object| {
                if object.turn == turn {
                    object.change(|object| {
                        object.view.is_open = answer.is_ok();
                        object.view.problem = match answer {
                            Ok(()) => String::new(),
                            Err(_) => "Your browser could not be opened. Copy the address and open it there yourself.".into(),
                        };
                    });
                }
            });
        });
    }

    fn ended(self: Pin<&mut Self>, turn: u64, answer: Result<(Account, Kept), Failure>) {
        if answer.is_ok() {
            // Whoever had to sign in again did.
            notices::take_back("sign-in");
        }
        if self.turn != turn {
            return;
        }
        self.change(|object| {
            object.stop = None;
            object.view.ends(answer.map(|(account, kept)| (account.login, kept == Kept::UntilExit)));
        });
    }
}

/// Tells the object that the user's turn has come, and hears whether it still wants this one.
async fn is_wanted(
    thread: &cxx_qt::CxxQtThread<qobject::SignIn>,
    turn: u64,
    (stop, address, code): (Stop, String, Option<(String, String)>),
) -> bool {
    let (sender, answer) = oneshot::channel();
    let told = thread.queue(move |object| {
        // The one that asks is there until it hears this.
        let _ = sender.send(object.begun(turn, stop, address, code));
    });
    told.is_ok() && answer.await == Ok(true)
}

impl cxx_qt::Initialize for qobject::SignIn {
    fn initialize(self: Pin<&mut Self>) {
        // Its first step has a name as well.
        self.change(|_| {});
    }
}
