//! `Questions`: the dialog for what the user has to decide before something goes on.

use core::pin::Pin;

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QString, QStringList};

use super::values::texts;
use crate::{
    desk::{self, News},
    questions::{self, Shown},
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
        #[qproperty(i32, number, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, title, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, text, READ, NOTIFY = shown_changed)]
        #[qproperty(QStringList, lines, READ, NOTIFY = shown_changed)]
        #[qproperty(QStringList, ways, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, deletes, READ, NOTIFY = shown_changed)]
        #[qproperty(i32, deleting, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, leave, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, can_stop_asking, READ, NOTIFY = shown_changed)]
        type Questions = super::QuestionsRust;

        /// Another question is asked, or none.
        #[qsignal]
        fn shown_changed(self: Pin<&mut Questions>);

        /// The dialog of the question with this number is closed: with the way of that number, or below zero with none.
        #[qinvokable]
        fn answer(self: &Questions, number: i32, way: i32, never_again: bool);
    }

    impl cxx_qt::Threading for Questions {}
    impl cxx_qt::Initialize for Questions {}
}

/// Behind [`qobject::Questions`].
#[derive(Default)]
pub struct QuestionsRust {
    /// 0 if nothing is asked.
    number: i32,
    title: QString,
    text: QString,
    lines: QStringList,
    ways: QStringList,
    deletes: bool,
    /// Which ways delete: the first is the lowest bit.
    deleting: i32,
    leave: QString,
    can_stop_asking: bool,
}

impl From<Shown> for QuestionsRust {
    fn from(shown: Shown) -> Self {
        Self {
            number: shown.number,
            title: QString::from(&shown.title),
            text: QString::from(&shown.text),
            lines: texts(shown.lines.iter().map(String::as_str)),
            ways: texts(shown.ways.iter().map(String::as_str)),
            deletes: shown.deletes,
            deleting: shown.deleting,
            leave: QString::from(shown.leave),
            can_stop_asking: shown.can_stop_asking,
        }
    }
}

impl qobject::Questions {
    fn answer(&self, number: i32, way: i32, never_again: bool) {
        questions::answer(number, usize::try_from(way).ok(), never_again);
    }

    fn look_again(mut self: Pin<&mut Self>) {
        *self.as_mut().rust_mut() = questions::shown().into();
        self.shown_changed();
    }
}

impl cxx_qt::Initialize for qobject::Questions {
    fn initialize(self: Pin<&mut Self>) {
        desk::news().listen(self.qt_thread(), |object, news| match news {
            News::Questions => object.look_again(),
            News::Repository => questions::another_is_open(),
            _ => {}
        });
        // What changed between the first look and now, nobody told.
        self.look_again();
    }
}
