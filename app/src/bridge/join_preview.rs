//! `JoinPreview`: behind the dialogs for merge, squash and rebase: what would come of it, before it is done. What is decided is in `branching.rs`.

use core::pin::Pin;

use asya_for_git_core::{BranchRow, Repo};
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

        /// Does what was looked at.
        #[qinvokable]
        fn go(self: &JoinPreview);
    }

    impl cxx_qt::Threading for JoinPreview {}
}

/// Behind [`qobject::JoinPreview`].
pub struct JoinPreviewRust {
    asking: Asking,
    /// The one that was open when the dialog opened, whatever is open later.
    repo: Option<Repo>,
    chosen: Option<(How, BranchRow)>,
    words: QString,
    /// The first ones of those that need the user, and how many more there are.
    files: QStringList,
    warns: bool,
    can: bool,
    loading: bool,
}

impl Default for JoinPreviewRust {
    fn default() -> Self {
        Self {
            asking: Asking::default(),
            repo: open::repo(),
            chosen: None,
            words: QString::default(),
            files: QStringList::default(),
            warns: false,
            can: false,
            loading: false,
        }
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

    fn look(mut self: Pin<&mut Self>, how: &QString, branch: &QString) {
        let how = How::named(&how.to_string());
        let row = self.repo.as_ref().and_then(|repo| branching::row(repo, &branch.to_string()));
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
        if let (Some(repo), Some((how, row)), true) = (&self.repo, &self.chosen, self.can) {
            doing::run_in(repo.clone(), how.command(row.reference.clone(), row.tip.clone()));
        }
    }
}
