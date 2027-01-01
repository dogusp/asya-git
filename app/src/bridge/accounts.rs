//! `Accounts`: who is signed in where, for lists and choices. The texts at one place in each list belong to one account.

use core::pin::Pin;

use asya_for_git_core::Event;
use asya_for_git_store::SavedAccount;
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QStringList;

use super::values::texts;
use crate::{desk, open, signing};

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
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
    fn look_again(mut self: Pin<&mut Self>) {
        *self.as_mut().rust_mut() = AccountsRust::of(desk::state().accounts());
        self.shown_changed();
    }
}
