//! `CheckedOut`: what is checked out, for the toolbar, and what waits in the middle of a merge or rebase. What is decided is in `branching.rs`.

use core::pin::Pin;

use asya_for_git_core::{Event, Part};
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;

use crate::{
    branching::{self, Standing},
    desk::{self, News},
    doing, open,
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
        #[qproperty(QString, branch, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, caption, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, worktree, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, waits, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, title, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, words, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, ours, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, theirs, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, can_go_on, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, can_skip, READ, NOTIFY = shown_changed)]
        type CheckedOut = super::CheckedOutRust;

        /// Something of it is another than before.
        #[qsignal]
        fn shown_changed(self: Pin<&mut CheckedOut>);

        /// Goes on with what waits.
        #[qinvokable]
        fn go_on(self: &CheckedOut);

        /// Leaves out the commit that waits.
        #[qinvokable]
        fn skip(self: &CheckedOut);

        /// Gives up what waits, after a question.
        #[qinvokable]
        fn give_up(self: &CheckedOut);

        /// Takes the entries of worktrees away whose folders are gone.
        #[qinvokable]
        fn clean_up(self: &CheckedOut);
    }

    impl cxx_qt::Threading for CheckedOut {}
    impl cxx_qt::Initialize for CheckedOut {}
}

/// Behind [`qobject::CheckedOut`].
#[derive(Default)]
pub struct CheckedOutRust {
    standing: Standing,
    branch: QString,
    caption: QString,
    worktree: QString,
    waits: bool,
    title: QString,
    words: QString,
    ours: QString,
    theirs: QString,
    can_go_on: bool,
    can_skip: bool,
}

impl From<Standing> for CheckedOutRust {
    fn from(standing: Standing) -> Self {
        Self {
            branch: QString::from(&standing.branch),
            caption: QString::from(standing.caption),
            worktree: QString::from(&standing.worktree),
            waits: standing.waits,
            title: QString::from(&standing.title),
            words: QString::from(&standing.text),
            ours: QString::from(&standing.ours),
            theirs: QString::from(standing.theirs),
            can_go_on: standing.can_go_on,
            can_skip: standing.can_skip,
            standing,
        }
    }
}

impl qobject::CheckedOut {
    fn look_again(mut self: Pin<&mut Self>) {
        let standing = branching::now();
        // Every change of a file comes by here.
        if standing != self.standing {
            *self.as_mut().rust_mut() = standing.into();
            self.shown_changed();
        }
    }

    fn go_on(&self) {
        branching::go_on();
    }

    fn skip(&self) {
        branching::skip();
    }

    fn give_up(&self) {
        branching::give_up();
    }

    fn clean_up(&self) {
        doing::run(asya_for_git_core::Command::PruneWorktrees);
    }
}

impl cxx_qt::Initialize for qobject::CheckedOut {
    fn initialize(self: Pin<&mut Self>) {
        desk::news().listen(self.qt_thread(), |object, news| {
            if news == News::Repository {
                object.look_again();
            }
        });
        open::events().listen(self.qt_thread(), |object, event| {
            if matches!(event, Event::Changed(id, Part::Status | Part::Refs) if open::is_open(id)) {
                object.look_again();
            }
        });
        self.look_again();
    }
}
