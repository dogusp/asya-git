//! `Notices`: the banner, and the dialog for what went wrong.

use core::pin::Pin;

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QString, QStringList};

use super::values::texts;
use crate::{
    desk::{self, News},
    notices::{self, Kind, Shown},
};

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
        #[qproperty(i32, banner_kind, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, banner_text, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, banner_action, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, has_problem, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, problem_title, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, problem_text, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, problem_details, READ, NOTIFY = shown_changed)]
        #[qproperty(QStringList, problem_ways, READ, NOTIFY = shown_changed)]
        type Notices = super::NoticesRust;

        /// Something of it is another than before.
        #[qsignal]
        fn shown_changed(self: Pin<&mut Notices>);

        /// The banner's button.
        #[qinvokable]
        fn act_on_banner(self: &Notices);

        /// The banner's ×.
        #[qinvokable]
        fn close_banner(self: &Notices);

        /// The dialog is closed: with the way out of this number, or below zero with none.
        #[qinvokable]
        fn close_problem(self: &Notices, way: i32);
    }

    impl cxx_qt::Threading for Notices {}
    impl cxx_qt::Initialize for Notices {}
}

/// Behind [`qobject::Notices`].
pub struct NoticesRust {
    /// As `Banner.Kind` has them.
    banner_kind: i32,
    banner_text: QString,
    banner_action: QString,
    has_problem: bool,
    problem_title: QString,
    problem_text: QString,
    problem_details: QString,
    problem_ways: QStringList,
}

impl From<Shown> for NoticesRust {
    fn from(shown: Shown) -> Self {
        Self {
            banner_kind: match shown.banner_kind {
                Kind::Done => 0,
                Kind::Info => 1,
                Kind::Warning => 2,
                Kind::Problem => 3,
            },
            banner_text: QString::from(&shown.banner_text),
            banner_action: QString::from(&shown.banner_action),
            has_problem: shown.has_trouble,
            problem_title: QString::from(&shown.title),
            problem_text: QString::from(&shown.text),
            problem_details: QString::from(&shown.details),
            problem_ways: texts(shown.ways),
        }
    }
}

impl Default for NoticesRust {
    fn default() -> Self {
        notices::shown().into()
    }
}

impl qobject::Notices {
    fn act_on_banner(&self) {
        notices::act_on_banner();
    }

    fn close_banner(&self) {
        notices::close_banner();
    }

    fn close_problem(&self, way: i32) {
        notices::close_trouble(usize::try_from(way).ok());
    }
}

impl cxx_qt::Initialize for qobject::Notices {
    fn initialize(self: Pin<&mut Self>) {
        desk::news().listen(self.qt_thread(), |object, news| {
            if news == News::Notices {
                object.look_again();
            }
        });
        // What changed between the first look and now, nobody told.
        self.look_again();
    }
}

impl qobject::Notices {
    fn look_again(mut self: Pin<&mut Self>) {
        *self.as_mut().rust_mut() = notices::shown().into();
        self.shown_changed();
    }
}
