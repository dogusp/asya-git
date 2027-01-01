//! `CheckedOut`: what is checked out, for the toolbar, and what waits in the middle of a merge or rebase. What is decided is in `branching.rs`.

use core::pin::Pin;

use asya_for_git_core::{Event, Part, Repo, Waiting};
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
        #[qproperty(QString, stuck, READ, NOTIFY = shown_changed)]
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
    /// The one that is shown.
    repo: Option<Repo>,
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
    stuck: QString,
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
            stuck: QString::from(&standing.stuck),
            standing,
            repo: None,
        }
    }
}

impl qobject::CheckedOut {
    fn look_again(mut self: Pin<&mut Self>) {
        let (standing, repo) = branching::now();
        // Every change of a file comes by here.
        if standing == self.standing {
            self.rust_mut().repo = repo;
            return;
        }
        *self.as_mut().rust_mut() = CheckedOutRust { repo, ..standing.into() };
        self.shown_changed();
    }

    /// What is shown and waits, if that repository and worktree is still the one that is open.
    fn what_waits(&self) -> Option<(Repo, Waiting)> {
        self.repo.clone().filter(open::is_here).zip(self.standing.waiting.clone())
    }

    fn go_on(&self) {
        if let Some((repo, waiting)) = self.what_waits() {
            branching::go_on(repo, waiting, None, false, |_| {});
        }
    }

    fn skip(&self) {
        if let Some((repo, waiting)) = self.what_waits() {
            branching::skip(repo, waiting);
        }
    }

    fn give_up(&self) {
        if let Some((repo, waiting)) = self.what_waits() {
            branching::give_up(repo, waiting);
        }
    }

    fn clean_up(&self) {
        if let Some(repo) = self.repo.clone().filter(open::is_here) {
            doing::run_in(repo, asya_for_git_core::Command::PruneWorktrees);
        }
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
