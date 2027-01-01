//! `Identity`: name and email for all commits of the user, as Git keeps them. They are filled from Git, or else from who is signed in.

use core::pin::Pin;

use asya_for_git_core::{ConfigKey, Git};
use asya_for_git_model::{Account, Failure, FailureKind};
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;

use crate::{asking, asking::Asking, desk, open, signing};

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
        #[qproperty(QString, name, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, email, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, busy, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, no_git, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, problem, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, name_problem, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, email_problem, READ, NOTIFY = shown_changed)]
        type Identity = super::IdentityRust;

        /// Something of it is another than before.
        #[qsignal]
        fn shown_changed(self: Pin<&mut Identity>);

        /// Git knows them now.
        #[qsignal]
        fn saved(self: Pin<&mut Identity>);

        /// Asks Git, which may have been installed meanwhile.
        #[qinvokable]
        fn look(self: Pin<&mut Identity>);

        /// Gives them to Git, for all repositories of the user.
        #[qinvokable]
        fn save(self: Pin<&mut Identity>, name: &QString, email: &QString);
    }

    impl cxx_qt::Threading for Identity {}
    impl cxx_qt::Initialize for Identity {}
}

/// Behind [`qobject::Identity`].
#[derive(Default)]
pub struct IdentityRust {
    asking: Asking,
    name: QString,
    email: QString,
    busy: bool,
    /// There is no Git, or one that is too old. `problem` says which.
    no_git: bool,
    problem: QString,
    name_problem: QString,
    email_problem: QString,
}

fn key(name: &str) -> Result<ConfigKey, Failure> {
    ConfigKey::new(name).map_err(|error| Failure::with_details(FailureKind::Unknown, error.to_string()))
}

async fn read(git: &Git) -> Result<(String, String), Failure> {
    let name = git.global_setting(&key("user.name")?).await?;
    let email = git.global_setting(&key("user.email")?).await?;
    Ok((name.unwrap_or_default(), email.unwrap_or_default()))
}

/// What Git does not know comes from the account.
fn filled((name, email): (String, String), account: Option<&Account>) -> (String, String) {
    let or = |text: String, other: Option<&String>| if text.trim().is_empty() { other.cloned().unwrap_or_default() } else { text };
    let of_account = account.map(|account| if account.name.is_empty() { &account.login } else { &account.name });
    (or(name, of_account), or(email, account.and_then(|account| account.emails.first())))
}

/// What is wrong with a name and an address. Git itself leaves these signs out of a commit without a word.
fn wrong(name: &str, email: &str) -> (&'static str, &'static str) {
    const SIGNS: [char; 3] = ['<', '>', '\n'];
    let of_name = match name.trim() {
        "" => "Type the name that your commits carry.",
        name if name.contains(SIGNS) => "A name can't have < or > in it.",
        _ => "",
    };
    let of_email = match email.trim() {
        "" => "Type the address that your commits carry.",
        email if email.contains(SIGNS) || !email.contains('@') || email.contains(char::is_whitespace) => "This is not an email address.",
        _ => "",
    };
    (of_name, of_email)
}

impl qobject::Identity {
    fn change(mut self: Pin<&mut Self>, change: impl FnOnce(&mut IdentityRust)) {
        change(&mut self.as_mut().rust_mut());
        self.shown_changed();
    }

    fn look(mut self: Pin<&mut Self>) {
        let Some(core) = open::core() else { return };
        self.as_mut().change(|object| {
            object.busy = true;
            object.problem = QString::default();
        });
        let thread = self.qt_thread();
        let question = async move {
            let git = core.look_for_git_again().await?;
            read(&git).await
        };
        self.rust_mut().asking.ask(thread, question, |object, answer: Result<(String, String), Failure>| {
            object.change(|object| {
                object.busy = false;
                let known = match answer {
                    Ok(known) => {
                        object.no_git = false;
                        known
                    }
                    Err(failure) => {
                        object.no_git = matches!(failure.kind, FailureKind::GitMissing | FailureKind::GitTooOld(_));
                        object.problem = QString::from(&failure.to_string());
                        Default::default()
                    }
                };
                let state = desk::state();
                let (name, email) = filled(known, state.accounts().first().map(|saved| &saved.account));
                (object.name, object.email) = (QString::from(&name), QString::from(&email));
            });
        });
    }

    fn save(mut self: Pin<&mut Self>, name: &QString, email: &QString) {
        let Some(core) = open::core() else { return };
        let (name, email) = (name.to_string().trim().to_owned(), email.to_string().trim().to_owned());
        let (of_name, of_email) = wrong(&name, &email);
        let is_good = of_name.is_empty() && of_email.is_empty() && !self.busy;
        let typed = (QString::from(&name), QString::from(&email));
        self.as_mut().change(|object| {
            object.name_problem = QString::from(of_name);
            object.email_problem = QString::from(of_email);
            object.problem = QString::default();
            (object.name, object.email) = typed;
            object.busy |= is_good;
        });
        if !is_good {
            return;
        }
        let save = move |_| async move {
            let git = core.git().await?;
            git.set_global_setting(&key("user.name")?, Some(&name)).await?;
            git.set_global_setting(&key("user.email")?, Some(&email)).await
        };
        asking::work("Saving your name and email", self.qt_thread(), save, |mut object, answer: Result<(), Failure>| {
            let is_saved = answer.is_ok();
            object.as_mut().change(|object| {
                object.busy = false;
                object.problem = answer.err().map(|failure| QString::from(&signing::sentence(&failure))).unwrap_or_default();
            });
            if is_saved {
                object.saved();
            }
        });
    }
}

impl cxx_qt::Initialize for qobject::Identity {
    fn initialize(self: Pin<&mut Self>) {
        self.look();
    }
}

#[cfg(test)]
mod tests {
    use asya_for_git_model::{AccountId, Host, ServiceKind};

    use super::*;

    fn mara() -> Account {
        Account {
            id: AccountId { service: ServiceKind::GitHub, host: Host::parse("git.example").unwrap(), user: "7".into() },
            login: "mara".into(),
            name: "Mara Lind".into(),
            emails: vec!["mara@example.org".into()],
            avatar: None,
        }
    }

    #[test]
    fn what_git_knows_goes_before_the_account() {
        let git = || ("Mara".to_owned(), String::new());
        assert_eq!(filled(git(), Some(&mara())), ("Mara".into(), "mara@example.org".into()));
        assert_eq!(filled(git(), None), git());
        let nameless = Account { name: String::new(), emails: Vec::new(), ..mara() };
        assert_eq!(filled(Default::default(), Some(&nameless)), ("mara".into(), String::new()));
    }

    #[test]
    fn each_field_says_what_is_wrong() {
        assert_eq!(wrong("Mara Lind", "mara@example.org"), ("", ""));
        for (name, email) in [("", ""), (" ", "mara"), ("Mara <x>", "mara @example.org"), ("a\nb", "<mara@example.org>")] {
            let (of_name, of_email) = wrong(name, email);
            assert!(of_name.ends_with('.'), "{name:?}");
            assert!(of_email.ends_with('.'), "{email:?}");
        }
    }
}
