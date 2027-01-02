//! `RemoteButton`: the last button of the toolbar, which fetches, pulls, pushes or publishes.

use core::pin::Pin;
use std::time::{Duration, Instant};

use asya_for_git_core::{Event, Part};
use asya_for_git_store::Moment;
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;

use crate::{
    desk::{self, News},
    doing, open, possible,
    syncing::{self, Shown},
    tags,
};

/// "4 minutes ago" is looked at again as often as this.
const LOOK: Duration = Duration::from_secs(30);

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
        #[qproperty(QString, kind, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, action, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, below, READ, NOTIFY = shown_changed)]
        #[qproperty(i32, ahead, READ, NOTIFY = shown_changed)]
        #[qproperty(i32, behind, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, usable, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, running, READ, NOTIFY = shown_changed)]
        #[qproperty(f64, progress, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, can_force, READ, NOTIFY = shown_changed)]
        type RemoteButton = super::RemoteButtonRust;

        /// Something of it is another than before.
        #[qsignal]
        fn shown_changed(self: Pin<&mut RemoteButton>);

        /// Does what it says.
        #[qinvokable]
        fn press(self: &RemoteButton);

        /// Replaces the branch at the remote, after a question.
        #[qinvokable]
        fn force_push(self: &RemoteButton);

        /// Stops what runs.
        #[qinvokable]
        fn stop(self: &RemoteButton);
    }

    impl cxx_qt::Threading for RemoteButton {}
    impl cxx_qt::Initialize for RemoteButton {}
}

/// Behind [`qobject::RemoteButton`].
#[allow(clippy::struct_excessive_bools, reason = "each is a state of its own that the interface asks for")]
pub struct RemoteButtonRust {
    kind: QString,
    action: QString,
    below: QString,
    ahead: i32,
    behind: i32,
    usable: bool,
    running: bool,
    progress: f64,
    can_force: bool,
    shown: Shown,
    /// Since when something runs.
    since: Option<Instant>,
    is_offline: bool,
    fetched: Option<Moment>,
}

impl Default for RemoteButtonRust {
    fn default() -> Self {
        Self::of(syncing::nothing())
    }
}

impl RemoteButtonRust {
    fn of(shown: Shown) -> Self {
        let number = |number: u32| i32::try_from(number).unwrap_or(i32::MAX);
        Self {
            kind: QString::from(shown.kind),
            action: QString::from(&shown.action),
            below: QString::from(&shown.below),
            ahead: number(shown.ahead),
            behind: number(shown.behind),
            usable: shown.is_usable,
            running: shown.is_running,
            progress: shown.part,
            can_force: shown.can_force,
            shown,
            since: None,
            is_offline: false,
            fetched: None,
        }
    }
}

impl qobject::RemoteButton {
    fn press(&self) {
        syncing::press();
    }

    fn force_push(&self) {
        syncing::force_push();
    }

    fn stop(&self) {
        if let Some(repo) = open::repo() {
            doing::stop(repo.id());
        }
    }

    fn look_again(mut self: Pin<&mut Self>) {
        let repo = open::repo();
        let runs = repo.as_ref().is_some_and(|repo| repo.running().is_some());
        let is_new = runs && self.since.is_none();
        let fetched = repo.as_ref().and_then(asya_for_git_core::Repo::fetched);
        {
            let mut object = self.as_mut().rust_mut();
            object.since = if runs { object.since.or_else(|| Some(Instant::now())) } else { None };
            if object.fetched != fetched {
                // They answered.
                (object.fetched, object.is_offline) = (fetched, false);
            }
        }
        if is_new {
            // What is over by then is not told of.
            let thread = self.qt_thread();
            desk::spawn(async move {
                tokio::time::sleep(syncing::QUIET).await;
                let _ = thread.queue(qobject::RemoteButton::look_again);
            });
        }
        let is_told = self.since.is_some_and(|since| since.elapsed() >= syncing::QUIET);
        let known = repo.as_ref().map(|repo| syncing::known(repo, is_told, self.is_offline));
        possible::look_again();
        let shown = known.as_ref().map_or_else(syncing::nothing, syncing::shown);
        if shown == self.shown {
            return;
        }
        {
            let mut object = self.as_mut().rust_mut();
            let (since, is_offline, fetched) = (object.since, object.is_offline, object.fetched);
            *object = RemoteButtonRust { since, is_offline, fetched, ..RemoteButtonRust::of(shown) };
        }
        self.shown_changed();
    }
}

/// The button also says which commits new tags take along.
fn count_along() {
    if let Some(repo) = open::repo() {
        tags::count(repo);
    }
}

impl cxx_qt::Initialize for qobject::RemoteButton {
    fn initialize(self: Pin<&mut Self>) {
        desk::news().listen(self.qt_thread(), |mut object, news| match news {
            News::Repository => {
                object.as_mut().rust_mut().is_offline = false;
                object.look_again();
                count_along();
            }
            News::Tags => {
                object.look_again();
                count_along();
            }
            _ => {}
        });
        open::events().listen(self.qt_thread(), |mut object, event| match event {
            Event::Changed(id, part) if open::is_open(id) && syncing::concerns(part) => {
                object.look_again();
                if part == Part::Refs {
                    count_along();
                } else if let Some(repo) = open::repo() {
                    tags::count_if_new(repo);
                }
            }
            Event::Running(id) if open::is_open(id) => object.look_again(),
            // The time of the last fetch stands in the list.
            Event::List | Event::Accounts => object.look_again(),
            Event::Background(Some(id), failure) if open::is_open(id) && syncing::is_offline(&failure) => {
                object.as_mut().rust_mut().is_offline = true;
                object.look_again();
            }
            _ => {}
        });
        let thread = self.qt_thread();
        desk::spawn(async move {
            loop {
                tokio::time::sleep(LOOK).await;
                if thread.queue(qobject::RemoteButton::look_again).is_err() {
                    return;
                }
            }
        });
        self.look_again();
        count_along();
    }
}
