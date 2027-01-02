//! `RepositoryFinder`: behind the dialogs that take a folder which is there already: adding a repository, and finding one whose folder moved.

use core::pin::Pin;
use std::path::PathBuf;

use asya_for_git_model::{Failure, FailureKind, RepositoryId};
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;

use crate::{
    adding, asking, listed,
    open::{self, Again},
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
        #[qproperty(bool, busy, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, problem, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, nothing_there, READ, NOTIFY = shown_changed)]
        type RepositoryFinder = super::RepositoryFinderRust;

        /// Something of it is another than before.
        #[qsignal]
        fn shown_changed(self: Pin<&mut RepositoryFinder>);

        /// It is in the list and being opened, or a question about it is: the dialog is done.
        #[qsignal]
        fn finished(self: Pin<&mut RepositoryFinder>);

        /// Puts the repository of this folder into the list and opens it.
        #[qinvokable]
        fn add(self: Pin<&mut RepositoryFinder>, folder: &QString);

        /// The repository with this key is in this folder now.
        #[qinvokable]
        fn locate(self: Pin<&mut RepositoryFinder>, key: &QString, folder: &QString);

        /// Something else was typed: what was wrong is said no more.
        #[qinvokable]
        fn forget(self: Pin<&mut RepositoryFinder>);
    }

    impl cxx_qt::Threading for RepositoryFinder {}
}

/// Behind [`qobject::RepositoryFinder`].
#[derive(Default)]
pub struct RepositoryFinderRust {
    busy: bool,
    problem: QString,
    /// There is no repository in the folder: one can be created.
    nothing_there: bool,
}

/// What came of it: the repository to open, or what is asked instead.
enum Found {
    Open(RepositoryId),
    Foreign(PathBuf, Again),
}

/// What is done once the owner of the folder is trusted: what was asked for here.
fn again(known: Option<RepositoryId>, folder: PathBuf) -> Again {
    match known {
        Some(id) => Again::Locate(id, folder),
        None => Again::Add(folder),
    }
}

impl qobject::RepositoryFinder {
    fn show(mut self: Pin<&mut Self>, busy: bool, problem: &str, nothing_there: bool) {
        {
            let mut object = self.as_mut().rust_mut();
            (object.busy, object.problem, object.nothing_there) = (busy, QString::from(problem), nothing_there);
        }
        self.shown_changed();
    }

    fn forget(self: Pin<&mut Self>) {
        // What is being added is not stopped half-way.
        if !self.busy {
            self.show(false, "", false);
        }
    }

    fn add(self: Pin<&mut Self>, folder: &QString) {
        self.find(None, folder);
    }

    fn locate(self: Pin<&mut Self>, key: &QString, folder: &QString) {
        if let Some(id) = listed::id(&key.to_string()) {
            self.find(Some(id), folder);
        }
    }

    fn find(mut self: Pin<&mut Self>, known: Option<RepositoryId>, folder: &QString) {
        let Some(core) = open::core().filter(|_| !self.busy) else { return };
        let folder = match adding::folder(&folder.to_string()) {
            Ok(folder) => folder,
            Err(problem) => return self.show(false, &problem, false),
        };
        self.as_mut().show(true, "", false);
        let thread = self.qt_thread();
        let look = move |_| async move {
            let answer = match known {
                Some(id) => core.locate(id, &folder).await.map(|()| id),
                None => core.add(&folder).await,
            };
            match answer {
                Ok(id) => Ok(Found::Open(id)),
                Err(failure) => match &failure.kind {
                    FailureKind::OwnedByOther(owned) => Ok(Found::Foreign(owned.clone(), again(known, folder))),
                    _ => Err(failure),
                },
            }
        };
        // It writes to the list, so nothing may cut it off.
        asking::work("Looking at the folder", thread, look, |mut object, answer| {
            match answer {
                Ok(Found::Open(id)) => open::open(id),
                Ok(Found::Foreign(folder, again)) => open::ask_owner(folder, again),
                Err(failure) => {
                    let nothing_there = matches!(failure.kind, FailureKind::RepositoryGone(_));
                    let problem = if nothing_there { "There is no repository in this folder.".to_owned() } else { told(&failure) };
                    return object.show(false, &problem, nothing_there);
                }
            }
            object.as_mut().show(false, "", false);
            object.finished();
        });
    }
}

/// A failure in one line: one that is not known says something only in its details.
pub(super) fn told(failure: &Failure) -> String {
    if failure.kind == FailureKind::Unknown && !failure.details.is_empty() {
        crate::signing::sentence(failure)
    } else {
        crate::asked::of_failure(failure)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finding_one_again_never_becomes_adding_another() {
        let id = RepositoryId(4);
        assert_eq!(again(Some(id), "/boats/lamp".into()), Again::Locate(id, "/boats/lamp".into()));
        assert_eq!(again(None, "/boats/lamp".into()), Again::Add("/boats/lamp".into()));
    }

    #[test]
    fn an_unknown_failure_says_what_it_knows() {
        assert_eq!(told(&Failure::with_details(FailureKind::Unknown, "fatal: no")), "Fatal: no.");
        assert_eq!(told(&Failure::new(FailureKind::DiskFull)), "The disk is full.");
    }
}
