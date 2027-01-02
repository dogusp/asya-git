//! `Cloner`: behind the dialog that clones: what was typed, how far it is, and what went wrong. If the dialog goes, the clone stops, and nothing of it
//! is left on the disk.

use core::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};

use asya_for_git_core::{CloneRequest, Event};
use asya_for_git_model::{AccountId, Failure, FailureKind, Progress, RepositoryId};
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;
use tokio_util::sync::CancellationToken;

use super::repository_finder::told;
use crate::{adding, asked, asking, desk, listed, open, signing};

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
        #[qproperty(QString, usual_folder, READ, CONSTANT)]
        #[qproperty(bool, busy, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, stopping, READ, NOTIFY = shown_changed)]
        #[qproperty(f64, part, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, words, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, problem, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, address_problem, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, folder_problem, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, needs_sign_in, READ, NOTIFY = shown_changed)]
        type Cloner = super::ClonerRust;

        /// Something of it is another than before.
        #[qsignal]
        fn shown_changed(self: Pin<&mut Cloner>);

        /// It is there and being opened.
        #[qsignal]
        fn finished(self: Pin<&mut Cloner>);

        /// The folder that a clone of this address gets below `parent`. Empty while one of them says nothing.
        #[qinvokable]
        fn target(self: &Cloner, address: &QString, parent: &QString) -> QString;

        /// Clones it into the folder `target` names. `account` is the one whose list it was chosen from, or empty.
        #[qinvokable]
        fn clone_it(self: Pin<&mut Cloner>, address: &QString, parent: &QString, account: &QString);

        /// Clones the repository with this key again, whose folder is gone: into the same folder, under the same name.
        #[qinvokable]
        fn clone_again(self: Pin<&mut Cloner>, key: &QString);

        /// Stops it. What was there already is removed again.
        #[qinvokable]
        fn stop(self: Pin<&mut Cloner>);

        /// Something else was typed: what was wrong is said no more.
        #[qinvokable]
        fn forget(self: Pin<&mut Cloner>);
    }

    impl cxx_qt::Threading for Cloner {}
    impl cxx_qt::Initialize for Cloner {}
}

/// Each clone has a number of its own, by which its progress comes.
static LAST: AtomicU64 = AtomicU64::new(0);

/// Behind [`qobject::Cloner`].
pub struct ClonerRust {
    usual_folder: QString,
    number: u64,
    stop: Option<CancellationToken>,
    busy: bool,
    stopping: bool,
    /// From 0 to 1, or below while nobody knows.
    part: f64,
    words: QString,
    problem: QString,
    address_problem: QString,
    folder_problem: QString,
    /// The server wants a sign-in, and a service of ours may have one.
    needs_sign_in: bool,
}

impl Default for ClonerRust {
    fn default() -> Self {
        Self {
            usual_folder: QString::from(&adding::usual_folder()),
            number: 0,
            stop: None,
            busy: false,
            stopping: false,
            part: -1.0,
            words: QString::default(),
            problem: QString::default(),
            address_problem: QString::default(),
            folder_problem: QString::default(),
            needs_sign_in: false,
        }
    }
}

impl Drop for ClonerRust {
    fn drop(&mut self) {
        if let Some(stop) = &self.stop {
            stop.cancel();
        }
    }
}

/// What was typed, checked: or what is wrong with the address and with the folder.
fn request(address: &str, parent: &str) -> Result<CloneRequest, (String, String)> {
    let address = adding::address(address);
    let parent = adding::folder(parent);
    let folder = match (&address, &parent) {
        (Ok(address), Ok(parent)) => adding::clone_folder(address, parent),
        _ => None,
    };
    match (address, folder) {
        (Ok(address), Some(folder)) => Ok(CloneRequest { address, folder, branch: None, submodules: true }),
        (Ok(_), None) if parent.is_ok() => Err(("This address names no repository.".into(), String::new())),
        (address, _) => Err((address.err().unwrap_or_default(), parent.err().unwrap_or_default())),
    }
}

impl qobject::Cloner {
    fn change(mut self: Pin<&mut Self>, change: impl FnOnce(&mut ClonerRust)) {
        change(&mut self.as_mut().rust_mut());
        self.shown_changed();
    }

    fn forget(self: Pin<&mut Self>) {
        self.change(|object| {
            object.problem = QString::default();
            object.address_problem = QString::default();
            object.folder_problem = QString::default();
            object.needs_sign_in = false;
        });
    }

    fn target(&self, address: &QString, parent: &QString) -> QString {
        request(&address.to_string(), &parent.to_string())
            .map(|request| QString::from(&request.folder.display().to_string()))
            .unwrap_or_default()
    }

    fn stop(self: Pin<&mut Self>) {
        self.change(|object| {
            if let Some(stop) = &object.stop {
                stop.cancel();
                object.stopping = true;
            }
        });
    }

    fn clone_it(mut self: Pin<&mut Self>, address: &QString, parent: &QString, account: &QString) {
        let Some(core) = open::core().filter(|_| !self.busy) else { return };
        self.as_mut().forget();
        let request = match request(&address.to_string(), &parent.to_string()) {
            Ok(request) => request,
            Err((of_address, of_folder)) => {
                return self.change(|object| {
                    object.address_problem = QString::from(&of_address);
                    object.folder_problem = QString::from(&of_folder);
                });
            }
        };
        let account: Option<AccountId> =
            signing::account(&account.to_string(), desk::state().accounts().iter().map(|saved| &saved.account.id));
        let name = request.address.repository().join("/");
        self.run(&name, move |number, stop| core.clone_repository(number, request, account, stop));
    }

    fn clone_again(mut self: Pin<&mut Self>, key: &QString) {
        let Some(core) = open::core().filter(|_| !self.busy) else { return };
        let Some(id) = listed::id(&key.to_string()) else { return };
        self.as_mut().forget();
        self.run(&listed::name(id), move |number, stop| async move { core.clone_again(number, id, stop).await.map(|()| id) });
    }

    /// Runs a clone with a number of its own, and opens what it made.
    fn run<F>(mut self: Pin<&mut Self>, name: &str, clone: impl FnOnce(u64, CancellationToken) -> F + Send + 'static)
    where
        F: Future<Output = Result<RepositoryId, Failure>> + Send + 'static,
    {
        let number = LAST.fetch_add(1, Ordering::Relaxed) + 1;
        let ours = CancellationToken::new();
        let stop = ours.clone();
        self.as_mut().change(|object| {
            object.number = number;
            object.stop = Some(stop);
            object.busy = true;
            object.part = -1.0;
            object.words = QString::from("Asking the server");
        });
        let work = move |stop: CancellationToken| async move {
            // By the button here, or because the window closes.
            let both = stop.child_token();
            let of_button = both.clone();
            let listening = tokio::spawn(async move {
                ours.cancelled().await;
                of_button.cancel();
            });
            let answer = clone(number, both).await;
            listening.abort();
            if let Ok(id) = &answer {
                open::open(*id);
            }
            answer
        };
        asking::work(format!("Cloning {name}"), self.qt_thread(), work, |mut object, answer: Result<RepositoryId, Failure>| {
            let is_there = answer.is_ok();
            object.as_mut().change(|object| {
                object.stop = None;
                object.busy = false;
                object.stopping = false;
                // What was stopped here is no problem.
                if let Some(failure) = answer.err().filter(|failure| failure.kind != FailureKind::Cancelled) {
                    object.needs_sign_in = matches!(failure.kind, FailureKind::SignIn(_) | FailureKind::NotFound);
                    let problem = match &failure.kind {
                        FailureKind::Exists(name) => format!("There is something in {name} already. Choose another folder."),
                        FailureKind::HostChanged(_) => asked::of_failure(&failure),
                        _ => told(&failure),
                    };
                    object.problem = QString::from(&problem);
                }
            });
            if is_there {
                object.finished();
            }
        });
    }

    fn goes_on(self: Pin<&mut Self>, number: u64, progress: &Progress) {
        if self.busy && self.number == number {
            self.change(|object| {
                object.part = progress.part().unwrap_or(-1.0);
                object.words = QString::from(&adding::words(progress));
            });
        }
    }
}

impl cxx_qt::Initialize for qobject::Cloner {
    fn initialize(self: Pin<&mut Self>) {
        open::events().listen(self.qt_thread(), |object, event| {
            if let Event::Cloning(number, progress) = event {
                object.goes_on(number, &progress);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_typed_is_checked_before_anything_runs() {
        let parent = std::env::temp_dir().display().to_string();
        let good = request("https://git.example/harbour/lamp.git", &parent).unwrap();
        assert_eq!(good.folder, std::env::temp_dir().join("lamp"));
        let (address, folder) = request("", "boats").unwrap_err();
        assert!(!address.is_empty() && !folder.is_empty());
        let (address, folder) = request("harbour/lamp", "").unwrap_err();
        assert!(address.is_empty() && !folder.is_empty());
    }
}
