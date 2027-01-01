//! `Publisher`: behind the dialog that publishes the open repository: under whom it can be put, and what came of it.

use core::pin::Pin;

use asya_for_git_core::{Command, Done, Outcome, Publish, Repo};
use asya_for_git_model::{AccountId, Capability, Failure, FailureKind, NewRepository, Owner, RemoteName, Visibility};
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QString, QStringList};
use tokio_util::sync::CancellationToken;

use super::repository_finder::told;
use crate::{
    adding,
    asking::{self, Asking},
    desk, doing, listed,
    notices::{self, Banner, Kind},
    open, shown, signing,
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
        #[qproperty(QString, usual_name, READ, CONSTANT)]
        #[qproperty(QStringList, owners, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, has_internal, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, loading, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, busy, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, stopping, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, problem, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, name_problem, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, needs_sign_in, READ, NOTIFY = shown_changed)]
        type Publisher = super::PublisherRust;

        /// Something of it is another than before.
        #[qsignal]
        fn shown_changed(self: Pin<&mut Publisher>);

        /// The repository is at the service: the dialog is done. Whatever else there is to say stands in the window.
        #[qsignal]
        fn finished(self: Pin<&mut Publisher>);

        /// Asks under whom this account can put it.
        #[qinvokable]
        fn load(self: Pin<&mut Publisher>, account: &QString);

        /// Whether everybody sees what is put under this owner, whatever is chosen. `owner` is a place in `owners`.
        #[qinvokable]
        fn always_public(self: &Publisher, owner: i32) -> bool;

        /// Publishes it under the owner at this place. `seen_by` is "private", "internal" or "public"; with `ssh` the remote is reached with the
        /// user's own key.
        #[qinvokable]
        fn publish(self: Pin<&mut Publisher>, owner: i32, name: &QString, description: &QString, seen_by: &QString, ssh: bool);

        /// Stops it.
        #[qinvokable]
        fn stop(self: Pin<&mut Publisher>);

        /// Something else was typed: what was wrong is said no more.
        #[qinvokable]
        fn forget(self: Pin<&mut Publisher>);
    }

    impl cxx_qt::Threading for Publisher {}
}

/// Behind [`qobject::Publisher`].
#[allow(clippy::struct_excessive_bools, reason = "each is a state of its own that the interface asks for")]
pub struct PublisherRust {
    asking: Asking,
    /// The one that was open when the dialog opened, whatever is open later.
    repo: Option<Repo>,
    account: Option<AccountId>,
    known: Vec<Owner>,
    stop: Option<CancellationToken>,
    usual_name: QString,
    /// Their names for people.
    owners: QStringList,
    /// The service can show it to everybody who is signed in there.
    has_internal: bool,
    loading: bool,
    busy: bool,
    stopping: bool,
    problem: QString,
    name_problem: QString,
    needs_sign_in: bool,
}

impl Default for PublisherRust {
    fn default() -> Self {
        let repo = open::repo();
        let name = repo.as_ref().map(|repo| adding::folder_name(&listed::name(repo.id()))).unwrap_or_default();
        Self {
            asking: Asking::default(),
            repo,
            account: None,
            known: Vec::new(),
            stop: None,
            usual_name: QString::from(&name),
            owners: QStringList::default(),
            has_internal: false,
            loading: false,
            busy: false,
            stopping: false,
            problem: QString::default(),
            name_problem: QString::default(),
            needs_sign_in: false,
        }
    }
}

/// Who sees it. What nobody knows is private: that can be changed afterwards, and the other way round it can't be taken back.
fn visibility(name: &str) -> Visibility {
    match name {
        "public" => Visibility::Public,
        "internal" => Visibility::Internal,
        _ => Visibility::Private,
    }
}

/// What the dialog says when the service did not make it.
fn not_made(failure: &Failure) -> String {
    match &failure.kind {
        // `origin` is a remote here, any other name is that of the repository there.
        FailureKind::Exists(name) if *name == RemoteName::origin().to_string() => "This repository has a remote \"origin\" already.".into(),
        FailureKind::Exists(_) => "There is a repository with this name already. Choose another name.".into(),
        _ => told(failure),
    }
}

impl qobject::Publisher {
    fn change(mut self: Pin<&mut Self>, change: impl FnOnce(&mut PublisherRust)) {
        change(&mut self.as_mut().rust_mut());
        self.shown_changed();
    }

    fn forget(self: Pin<&mut Self>) {
        self.change(|object| {
            object.problem = QString::default();
            object.name_problem = QString::default();
            object.needs_sign_in = false;
        });
    }

    fn load(mut self: Pin<&mut Self>, account: &QString) {
        let Some(core) = open::core().filter(|_| !self.busy) else { return };
        let state = desk::state();
        let account = signing::account(&account.to_string(), state.accounts().iter().map(|saved| &saved.account.id));
        let abilities = account.as_ref().and_then(|account| core.abilities(account).ok());
        let can_create = abilities.as_ref().is_some_and(|(can, _)| can.has(Capability::CreateRepository));
        self.as_mut().change(|object| {
            object.asking.forget();
            object.account.clone_from(&account);
            object.known.clear();
            object.owners = QStringList::default();
            object.has_internal = abilities.as_ref().is_some_and(|(can, _)| can.has(Capability::InternalRepositories));
            object.loading = can_create;
            object.name_problem = QString::default();
            object.needs_sign_in = false;
            let cannot = account.is_some() && !can_create;
            object.problem = if cannot { QString::from("No repository can be made at this server from here.") } else { QString::default() };
        });
        let Some(account) = account.filter(|_| can_create) else { return };
        let thread = self.qt_thread();
        let question = async move { core.owners(&account).await };
        self.rust_mut().asking.ask(thread, question, |object, answer: Result<Vec<Owner>, Failure>| {
            object.change(|object| {
                object.loading = false;
                match answer {
                    Ok(owners) => {
                        object.owners = owners.iter().map(|owner| QString::from(&shown::line(&owner.name))).collect();
                        object.known = owners;
                    }
                    Err(failure) => {
                        object.needs_sign_in = matches!(failure.kind, FailureKind::SignIn(_));
                        object.problem = QString::from(&told(&failure));
                    }
                }
            });
        });
    }

    fn owner(&self, place: i32) -> Option<&Owner> {
        usize::try_from(place).ok().and_then(|place| self.known.get(place))
    }

    fn always_public(&self, owner: i32) -> bool {
        self.owner(owner).is_some_and(|owner| owner.is_public)
    }

    fn stop(self: Pin<&mut Self>) {
        self.change(|object| {
            if let Some(stop) = &object.stop {
                stop.cancel();
                object.stopping = true;
            }
        });
    }

    fn publish(mut self: Pin<&mut Self>, owner: i32, name: &QString, description: &QString, seen_by: &QString, ssh: bool) {
        let (Some(repo), Some(account), false) = (self.repo.clone(), self.account.clone(), self.busy) else { return };
        let Some(owner) = self.owner(owner).map(|owner| owner.key.clone()) else { return };
        self.as_mut().forget();
        let name = name.to_string().trim().to_owned();
        if name.is_empty() || adding::folder_name(&name) != name {
            return self.change(|object| {
                object.name_problem = QString::from("Use letters, digits, hyphens, dots and underscores, and no spaces.");
            });
        }
        if repo.branch().is_none() {
            return self.change(|object| object.problem = QString::from("Switch to a branch first: a commit alone can't be published."));
        }
        let new = NewRepository {
            owner,
            name: name.clone(),
            description: description.to_string().trim().to_owned(),
            visibility: visibility(&seen_by.to_string()),
        };
        let request = Publish { account, new, over_ssh: ssh };
        let ours = CancellationToken::new();
        let stop = ours.clone();
        self.as_mut().change(|object| {
            object.stop = Some(stop);
            object.busy = true;
        });
        notices::action_begins();
        let work = move |stop: CancellationToken| async move {
            // By the button here, or because the window closes.
            let both = stop.child_token();
            let of_button = both.clone();
            let listening = tokio::spawn(async move {
                ours.cancelled().await;
                of_button.cancel();
            });
            let answer = repo.publish(request, both).await;
            listening.abort();
            settle(&repo, answer)
        };
        asking::work(format!("Publishing {name}"), self.qt_thread(), work, |mut object, answer: Result<(), Failure>| {
            let is_there = answer.is_ok();
            object.as_mut().change(|object| {
                object.stop = None;
                object.busy = false;
                object.stopping = false;
                // What was stopped here is no problem.
                if let Some(failure) = answer.err().filter(|failure| failure.kind != FailureKind::Cancelled) {
                    object.needs_sign_in = matches!(failure.kind, FailureKind::SignIn(_));
                    object.problem = QString::from(&not_made(&failure));
                }
            });
            if is_there {
                object.finished();
            }
        });
    }
}

/// Tells what came of it, whether or not the dialog is still there. An error is left for the dialog: then there is no repository at the service.
fn settle(repo: &Repo, answer: Result<Outcome, Failure>) -> Result<(), Failure> {
    let origin = RemoteName::origin();
    match answer {
        Ok(Outcome::Done(Done { words, notes, .. })) => {
            let kind = if notes.is_empty() { Kind::Done } else { Kind::Warning };
            let words = if words.is_empty() { "The repository is published.".to_owned() } else { words };
            let all = std::iter::once(words).chain(notes.into_iter().map(|note| note.text)).collect::<Vec<_>>().join(" ");
            notices::show(Banner::new(kind, all));
            Ok(())
        }
        // Sending the branch has a question, which is asked where all such questions are.
        Ok(Outcome::Ask(_)) => {
            if let Some(branch) = repo.branch() {
                doing::run_in(repo.clone(), Command::Publish(origin, branch));
            }
            Ok(())
        }
        // `Exists` says that `origin` was there before.
        Err(failure) if !matches!(failure.kind, FailureKind::Exists(_)) && repo.remotes().iter().any(|remote| remote.name == origin) => {
            let title =
                "The repository is at the service now, but its branch was not sent. \"Publish branch\" in the toolbar tries it again.";
            notices::failed(title, &failure, &[]);
            Ok(())
        }
        Err(failure) => Err(failure),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_nobody_knows_is_private() {
        assert_eq!(
            ["public", "internal", "private", ""].map(visibility),
            [Visibility::Public, Visibility::Internal, Visibility::Private, Visibility::Private]
        );
    }

    #[test]
    fn a_name_that_is_taken_is_told_from_a_remote_that_is_there() {
        let exists = |name: &str| not_made(&Failure::new(FailureKind::Exists(name.into())));
        assert!(exists("origin").contains("remote") && exists("harbour/lamp").contains("another name"));
        assert_eq!(not_made(&Failure::new(FailureKind::DiskFull)), "The disk is full.");
    }
}
