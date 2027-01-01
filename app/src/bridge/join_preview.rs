//! `JoinPreview`: behind the dialogs for merge, squash and rebase: what would come of it, before it is done. What is decided is in `branching.rs`.

use core::pin::Pin;

use asya_for_git_core::{BranchRow, Event, Part, Repo};
use asya_for_git_model::Revision;
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QString, QStringList};

use super::{repository_finder::told, values::texts};
use crate::{
    asking::Asking,
    branching::{self, Foreseen, How},
    doing, open,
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
        #[qproperty(QString, branch, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, words, READ, NOTIFY = shown_changed)]
        #[qproperty(QStringList, files, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, warns, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, can, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, loading, READ, NOTIFY = shown_changed)]
        type JoinPreview = super::JoinPreviewRust;

        /// Something of it is another than before.
        #[qsignal]
        fn shown_changed(self: Pin<&mut JoinPreview>);

        /// Looks what "merge", "squash" or "rebase" with the branch of this full name would do.
        #[qinvokable]
        fn look(self: Pin<&mut JoinPreview>, how: &QString, branch: &QString);

        /// Does what was looked at, in the repository where it was looked at. If another one is open by now, nothing.
        #[qinvokable]
        fn go(self: &JoinPreview);
    }

    impl cxx_qt::Threading for JoinPreview {}
    impl cxx_qt::Initialize for JoinPreview {}
}

/// Behind [`qobject::JoinPreview`].
pub struct JoinPreviewRust {
    asking: Asking,
    /// The one that was open when the dialog opened, whatever is open later.
    repo: Option<Repo>,
    chosen: Option<(How, BranchRow)>,
    /// What is checked out there, into which the other one comes.
    branch: QString,
    words: QString,
    /// The first ones of those that need the user, and how many more there are.
    files: QStringList,
    warns: bool,
    can: bool,
    loading: bool,
}

impl Default for JoinPreviewRust {
    fn default() -> Self {
        let repo = open::repo();
        Self {
            asking: Asking::default(),
            branch: QString::from(&here(repo.as_ref())),
            repo,
            chosen: None,
            words: QString::default(),
            files: QStringList::default(),
            warns: false,
            can: false,
            loading: false,
        }
    }
}

fn here(repo: Option<&Repo>) -> String {
    repo.and_then(Repo::branch).map_or_else(|| "what is checked out".to_owned(), |branch| branch.to_string())
}

impl cxx_qt::Initialize for qobject::JoinPreview {
    fn initialize(self: Pin<&mut Self>) {
        open::events().listen(self.qt_thread(), |object, event| {
            if let Event::Changed(id, Part::Refs | Part::Status) = event
                && object.repo.as_ref().is_some_and(|repo| repo.id() == id)
            {
                object.look_again();
            }
        });
    }
}

impl qobject::JoinPreview {
    fn show(mut self: Pin<&mut Self>, foreseen: &Foreseen, is_loading: bool) {
        let mut object = self.as_mut().rust_mut();
        object.words = QString::from(&foreseen.words);
        object.files = texts(branching::some(&foreseen.files).iter().map(String::as_str));
        object.warns = foreseen.warns;
        object.can = foreseen.can;
        object.loading = is_loading;
        self.shown_changed();
    }

    fn look(self: Pin<&mut Self>, how: &QString, branch: &QString) {
        self.look_at(How::named(&how.to_string()), &branch.to_string());
    }

    /// Something changed. What is shown is looked at anew if it is about that.
    fn look_again(self: Pin<&mut Self>) {
        let (Some(repo), Some((how, shown))) = (&self.repo, &self.chosen) else { return };
        let reference = shown.reference.to_string();
        let tip = branching::row(repo, &reference).map(|row| row.tip);
        if branching::is_outdated((&self.branch.to_string(), &shown.tip), &here(Some(repo)), tip.as_ref()) {
            let how = *how;
            self.look_at(how, &reference);
        }
    }

    fn look_at(mut self: Pin<&mut Self>, how: How, reference: &str) {
        let row = self.repo.as_ref().and_then(|repo| branching::row(repo, reference));
        let branch = QString::from(&here(self.repo.as_ref()));
        self.as_mut().rust_mut().branch = branch;
        self.as_mut().rust_mut().chosen = row.clone().map(|row| (how, row));
        let (Some(repo), Some(row)) = (self.repo.clone(), row) else {
            self.as_mut().rust_mut().asking.forget();
            self.show(&Foreseen::default(), false);
            return;
        };
        self.as_mut().show(&Foreseen::default(), true);
        let thread = self.qt_thread();
        // The commit that was seen, as the command takes it too.
        let question = async move { repo.look_ahead(&Revision::Object(row.tip)).await };
        self.rust_mut().asking.ask(thread, question, move |object, answer| {
            let foreseen = match answer {
                Ok(ahead) => branching::foresee(how, &ahead),
                Err(failure) => Foreseen { words: told(&failure), warns: true, ..Foreseen::default() },
            };
            object.show(&foreseen, false);
        });
    }

    fn go(&self) {
        if let (Some(repo), Some((how, row)), true) = (&self.repo, &self.chosen, self.can)
            && open::is_here(repo)
        {
            doing::run_in(repo.clone(), how.command(row.reference.clone(), row.tip.clone()));
        }
    }
}
