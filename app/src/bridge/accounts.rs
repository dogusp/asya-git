//! `Accounts`: who is signed in where, for lists and choices. The texts at one place in each list belong to one account.

use core::pin::Pin;

use asya_for_git_core::Event;
use asya_for_git_store::SavedAccount;
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QString, QStringList};

use super::values::texts;
use crate::{desk, notices, open, preferences, signing};

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        /// Text.
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qstringlist.h");
        /// Texts.
        type QStringList = cxx_qt_lib::QStringList;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_singleton]
        #[qproperty(QStringList, keys, READ, NOTIFY = shown_changed)]
        #[qproperty(QStringList, logins, READ, NOTIFY = shown_changed)]
        #[qproperty(QStringList, servers, READ, NOTIFY = shown_changed)]
        type Accounts = super::AccountsRust;

        /// Something of it is another than before.
        #[qsignal]
        fn shown_changed(self: Pin<&mut Accounts>);
    }

    #[auto_cxx_name]
    extern "RustQt" {
        /// Signs out of the account with this key, after a question.
        #[qinvokable]
        fn sign_out(self: &Accounts, key: &QString);

        /// Whether organisations there have to allow Asya for Git before it sees their repositories.
        #[qinvokable]
        fn hides_groups(self: &Accounts, key: &QString) -> bool;

        /// Opens the page where that is done.
        #[qinvokable]
        fn open_groups(self: &Accounts, key: &QString);
    }

    impl cxx_qt::Threading for Accounts {}
    impl cxx_qt::Initialize for Accounts {}
}

/// Behind [`qobject::Accounts`].
#[derive(Default)]
pub struct AccountsRust {
    /// What other objects take for an account.
    keys: QStringList,
    logins: QStringList,
    servers: QStringList,
}

impl AccountsRust {
    fn of(accounts: &[SavedAccount]) -> Self {
        let keys: Vec<_> = accounts.iter().map(|saved| signing::account_key(&saved.account.id)).collect();
        Self {
            keys: texts(keys.iter().map(String::as_str)),
            logins: texts(accounts.iter().map(|saved| saved.account.login.as_str())),
            servers: texts(accounts.iter().map(|saved| saved.account.id.host.as_str())),
        }
    }
}

fn groups_page(key: &QString) -> Option<String> {
    let state = desk::state();
    let account = signing::account(&key.to_string(), state.accounts().iter().map(|saved| &saved.account.id))?;
    open::core()?.groups_page(&account)
}

impl cxx_qt::Initialize for qobject::Accounts {
    fn initialize(self: Pin<&mut Self>) {
        open::events().listen(self.qt_thread(), |object, event| {
            if event == Event::Accounts {
                object.look_again();
            }
        });
        self.look_again();
    }
}

impl qobject::Accounts {
    fn sign_out(&self, key: &QString) {
        let state = desk::state();
        let Some(id) = signing::account(&key.to_string(), state.accounts().iter().map(|saved| &saved.account.id)) else { return };
        let login = state.accounts().iter().find(|saved| saved.account.id == id).map(|saved| saved.account.login.clone());
        preferences::sign_out_asking(id, &login.unwrap_or_default());
    }

    #[expect(clippy::unused_self, reason = "QML calls it on the object")]
    fn hides_groups(&self, key: &QString) -> bool {
        groups_page(key).is_some()
    }

    #[expect(clippy::unused_self, reason = "QML calls it on the object")]
    fn open_groups(&self, key: &QString) {
        let (Some(core), Some(page)) = (open::core(), groups_page(key)) else { return };
        desk::spawn(async move {
            if let Err(failure) = core.open_page(&page, None).await {
                notices::failed("The page could not be opened.", &failure, &[]);
            }
        });
    }

    fn look_again(mut self: Pin<&mut Self>) {
        *self.as_mut().rust_mut() = AccountsRust::of(desk::state().accounts());
        self.shown_changed();
    }
}
