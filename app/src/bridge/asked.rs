//! `Asked`: what `ssh` or `git` asks while it runs, for the dialogs `app/qml/Window/Asked*.qml`. What is typed passes through and is kept nowhere.

use core::pin::Pin;

use asya_for_git_core::Reply;
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;
use secrecy::SecretString;

use crate::{
    asked::{self, Shown, Words},
    desk::{self, News},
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
        #[qproperty(QString, number, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, title, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, text, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, elsewhere, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, subject, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, user, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, quote, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, key_kind, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, fingerprint, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, warning, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, hint, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, details, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, field, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, problem, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, can_remember, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, needs_text, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, starts_in_field, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, yes, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, leave, READ, NOTIFY = shown_changed)]
        type Asked = super::AskedRust;

        /// Another question is asked, or none.
        #[qsignal]
        fn shown_changed(self: Pin<&mut Asked>);

        /// Yes to the question with this number.
        #[qinvokable]
        fn accept(self: &Asked, number: &QString);

        /// What was typed for it. False, and it is still asked, if that is too long.
        #[qinvokable]
        fn give_text(self: &Asked, number: &QString, text: &QString, remember: bool) -> bool;

        /// Its dialog was closed.
        #[qinvokable]
        fn decline(self: &Asked, number: &QString);
    }

    impl cxx_qt::Threading for Asked {}
    impl cxx_qt::Initialize for Asked {}
}

/// Behind [`qobject::Asked`].
#[derive(Default)]
pub struct AskedRust {
    /// Empty if nothing is asked. A text, as the core's numbers are larger than QML's.
    number: QString,
    title: QString,
    text: QString,
    elsewhere: QString,
    subject: QString,
    user: QString,
    quote: QString,
    key_kind: QString,
    fingerprint: QString,
    warning: QString,
    hint: QString,
    details: QString,
    field: QString,
    problem: QString,
    can_remember: bool,
    needs_text: bool,
    starts_in_field: bool,
    yes: QString,
    leave: QString,
}

impl From<Shown> for AskedRust {
    fn from(shown: Shown) -> Self {
        let Shown { number, elsewhere, words } = shown;
        // Which dialog it is, the window was told with `wanted`.
        let Words {
            dialog: _,
            title,
            text,
            subject,
            user,
            quote,
            key_kind,
            fingerprint,
            warning,
            hint,
            details,
            field,
            problem,
            can_remember,
            needs_text,
            starts_in_field,
            yes,
            leave,
        } = words;
        Self {
            number: number.map(|number| QString::from(&number.to_string())).unwrap_or_default(),
            title: QString::from(title),
            text: QString::from(text),
            elsewhere: QString::from(&elsewhere),
            subject: QString::from(&subject),
            user: QString::from(&user),
            quote: QString::from(&quote),
            key_kind: QString::from(&key_kind),
            fingerprint: QString::from(&fingerprint),
            warning: QString::from(&warning),
            hint: QString::from(&hint),
            details: QString::from(&details),
            field: QString::from(field),
            problem: QString::from(problem),
            can_remember,
            needs_text,
            starts_in_field,
            yes: QString::from(yes),
            leave: QString::from(leave),
        }
    }
}

fn number(number: &QString) -> Option<u64> {
    number.to_string().parse().ok()
}

impl qobject::Asked {
    fn accept(&self, asked: &QString) {
        if let Some(number) = number(asked) {
            asked::answer(number, Reply::Yes);
        }
    }

    fn give_text(&self, asked: &QString, text: &QString, remember: bool) -> bool {
        // For one that is not asked any more there is nothing to mend.
        number(asked).is_none_or(|number| asked::answer_text(number, SecretString::from(text.to_string()), remember))
    }

    fn decline(&self, asked: &QString) {
        if let Some(number) = number(asked) {
            asked::answer(number, Reply::No);
        }
    }

    fn look_again(mut self: Pin<&mut Self>) {
        *self.as_mut().rust_mut() = asked::shown().into();
        self.shown_changed();
    }
}

impl cxx_qt::Initialize for qobject::Asked {
    fn initialize(self: Pin<&mut Self>) {
        // With another repository open, the one it is about may have to be named.
        desk::news().listen(self.qt_thread(), |object, news| {
            if matches!(news, News::Ssh | News::Repository) {
                object.look_again();
            }
        });
        // What changed between the first look and now, nobody told.
        self.look_again();
    }
}
