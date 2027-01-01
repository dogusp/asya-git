//! `Stashed`: what is put aside on this branch. What is decided is in `stashing.rs`.

use core::pin::Pin;
use std::time::SystemTime;

use asya_for_git_core::{Command, Compared, Event, FileChange, Part, Repo, Wanted};
use asya_for_git_model::{Failure, RepoPath, Stash};
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QString, QStringList};

use super::values::texts;
use crate::{
    asking::Asking,
    desk::{self, News},
    diff::{self, Spot, Target},
    doing, open, possible, stashing,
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
        #[qproperty(bool, there, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, shown, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, words, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, in_the_way, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, problem, READ, NOTIFY = shown_changed)]
        #[qproperty(QStringList, files, READ, NOTIFY = shown_changed)]
        #[qproperty(i32, current, READ, NOTIFY = shown_changed)]
        type Stashed = super::StashedRust;

        /// Something of it is another than before.
        #[qsignal]
        fn shown_changed(self: Pin<&mut Stashed>);

        /// Shows its files beside the list of changes, or not any more.
        #[qinvokable]
        fn show(self: Pin<&mut Stashed>, is_shown: bool);

        /// Shows the diff of the file in this place.
        #[qinvokable]
        fn look(self: Pin<&mut Stashed>, place: i32);

        /// Brings the changes back.
        #[qinvokable]
        fn restore(self: &Stashed);

        /// Throws them away, after a question.
        #[qinvokable]
        fn discard(self: &Stashed);
    }

    impl cxx_qt::Threading for Stashed {}
    impl cxx_qt::Initialize for Stashed {}
}

/// Behind [`qobject::Stashed`].
#[derive(Default)]
pub struct StashedRust {
    there: bool,
    shown: bool,
    words: QString,
    in_the_way: QString,
    /// Why its files can't be shown.
    problem: QString,
    files: QStringList,
    current: i32,
    /// Where that was read: all worktrees have the same stashes, and it comes back into this one alone.
    repo: Option<Repo>,
    stash: Option<Stash>,
    changes: Vec<FileChange>,
    asking: Asking,
    asking_way: Asking,
    asking_files: Asking,
}

/// The stash of the branch, and the files that keep it from coming back.
async fn look_up(repo: Repo) -> Result<Option<(Stash, Vec<RepoPath>)>, Failure> {
    let Some(stash) = stashing::of_branch(repo.stashes().await?, repo.branch().as_ref()) else { return Ok(None) };
    let paths = repo.stash_in_the_way(&stash.commit).await?;
    Ok(Some((stash, paths)))
}

impl qobject::Stashed {
    /// Where it was read, if that is still what is open.
    fn here(&self) -> Option<Repo> {
        self.repo.clone().filter(open::is_here)
    }

    fn look_again(mut self: Pin<&mut Self>) {
        let Some(repo) = open::repo() else {
            self.as_mut().rust_mut().asking.forget();
            self.as_mut().rust_mut().asking_way.forget();
            self.take(None);
            return;
        };
        let (thread, asked) = (self.qt_thread(), repo.clone());
        // It is answered with the stash.
        self.as_mut().rust_mut().asking_way.forget();
        self.as_mut().rust_mut().asking.ask(thread, look_up(repo), |mut object, answer| match answer {
            Ok(found) => {
                object.as_mut().rust_mut().repo = Some(asked);
                object.take(found);
            }
            // What was known stays: it is still put aside.
            Err(failure) => tracing::warn!(%failure, "the stashes could not be read"),
        });
    }

    /// Files have changed: the stash is the same, but another one can be in its way.
    fn look_at_the_way(mut self: Pin<&mut Self>) {
        let Some((repo, stash)) = self.here().zip(self.stash.as_ref().map(|stash| stash.commit.clone())) else { return };
        let (thread, asked) = (self.qt_thread(), stash.clone());
        let question = async move { repo.stash_in_the_way(&stash).await };
        self.as_mut().rust_mut().asking_way.ask(thread, question, move |mut object, answer| {
            if object.stash.as_ref().is_none_or(|stash| stash.commit != asked) {
                return;
            }
            match answer {
                Ok(paths) => {
                    object.as_mut().rust_mut().in_the_way = QString::from(&stashing::in_the_way(&paths));
                    object.tell();
                }
                Err(failure) => tracing::warn!(%failure, "what is in the way of the stash could not be read"),
            }
        });
    }

    fn take(mut self: Pin<&mut Self>, found: Option<(Stash, Vec<RepoPath>)>) {
        let (stash, paths) = found.map_or((None, Vec::new()), |(stash, paths)| (Some(stash), paths));
        let is_other = self.stash.as_ref().map(|stash| &stash.commit) != stash.as_ref().map(|stash| &stash.commit);
        {
            let mut object = self.as_mut().rust_mut();
            object.there = stash.is_some();
            object.words = QString::from(&stash.as_ref().map(|stash| stashing::words(stash, SystemTime::now())).unwrap_or_default());
            object.in_the_way = QString::from(&stashing::in_the_way(&paths));
            object.stash = stash;
        }
        if is_other {
            // Another one, or none: what was shown is over.
            self.show(false);
        } else {
            self.tell();
        }
    }

    fn tell(self: Pin<&mut Self>) {
        stashing::set_shown(self.shown);
        possible::look_again();
        self.shown_changed();
    }

    fn show(mut self: Pin<&mut Self>, is_shown: bool) {
        let wanted = self.here().zip(self.stash.clone()).filter(|_| is_shown);
        {
            let mut object = self.as_mut().rust_mut();
            object.shown = wanted.is_some();
            (object.changes, object.files, object.current) = (Vec::new(), QStringList::default(), -1);
            object.problem = QString::default();
            object.asking_files.forget();
        }
        diff::show(Spot::Stash, None);
        if let Some((repo, stash)) = wanted {
            let thread = self.qt_thread();
            let question = async move { repo.files(&Compared::Stash(stash.commit)).await };
            self.as_mut().rust_mut().asking_files.ask(thread, question, |mut object, answer| match answer {
                Ok(changes) => {
                    let names: Vec<_> = changes.iter().map(|change| change.path.to_string()).collect();
                    {
                        let mut object = object.as_mut().rust_mut();
                        object.files = texts(names.iter().map(String::as_str));
                        object.changes = changes;
                    }
                    object.look(0);
                }
                Err(failure) => {
                    object.as_mut().rust_mut().problem = QString::from(&failure.to_string());
                    object.tell();
                }
            });
        }
        self.tell();
    }

    fn look(mut self: Pin<&mut Self>, place: i32) {
        let change = usize::try_from(place).ok().and_then(|place| self.changes.get(place)).cloned();
        let target = self.here().zip(self.stash.as_ref()).zip(change).map(|((repo, stash), change)| Target {
            repo,
            compared: Compared::Stash(stash.commit.clone()),
            file: Wanted { path: change.path, from: change.from, kind: change.kind, untracked: false },
        });
        self.as_mut().rust_mut().current = if target.is_some() { place } else { -1 };
        diff::show(Spot::Stash, target);
        self.tell();
    }

    fn restore(&self) {
        if let (Some(repo), Some(stash), true) = (self.here(), &self.stash, self.in_the_way.is_empty()) {
            doing::run_in(repo, Command::Unstash(stash.commit.clone()));
        }
    }

    fn discard(&self) {
        if let (Some(repo), Some(stash)) = (self.here(), &self.stash) {
            stashing::discard(repo, stash);
        }
    }
}

impl cxx_qt::Initialize for qobject::Stashed {
    fn initialize(mut self: Pin<&mut Self>) {
        self.as_mut().rust_mut().current = -1;
        desk::news().listen(self.qt_thread(), |object, news| {
            if news == News::Repository {
                object.look_again();
            }
        });
        open::events().listen(self.qt_thread(), |object, event| match event {
            Event::Changed(id, Part::Refs) if open::is_open(id) => object.look_again(),
            // This comes with every file that is saved or chosen.
            Event::Changed(id, Part::Status) if open::is_open(id) => object.look_at_the_way(),
            _ => {}
        });
        self.look_again();
    }
}
