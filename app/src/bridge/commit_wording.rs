//! `CommitWording`: the message of commits that are made again, for its dialog.

use cxx_qt_lib::QString;

use crate::history::rewriting::{self, Wording};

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
        #[qproperty(QString, title, READ, CONSTANT)]
        #[qproperty(QString, button, READ, CONSTANT)]
        #[qproperty(QString, summary, READ, CONSTANT)]
        #[qproperty(QString, description, READ, CONSTANT)]
        #[qproperty(bool, pushed, READ, CONSTANT)]
        type CommitWording = super::CommitWordingRust;

        /// Makes the commits again with this message.
        #[qinvokable]
        fn save(self: &CommitWording, summary: &QString, description: &QString);
    }
}

/// Behind [`qobject::CommitWording`].
pub struct CommitWordingRust {
    title: QString,
    button: QString,
    summary: QString,
    description: QString,
    /// These commits are at the remote already.
    pushed: bool,
    wording: Option<Wording>,
}

impl Default for CommitWordingRust {
    fn default() -> Self {
        let wording = rewriting::wording();
        let text = |of: fn(&Wording) -> &str| QString::from(wording.as_ref().map_or("", of));
        Self {
            title: text(|wording| &wording.title),
            button: text(|wording| wording.button),
            summary: text(|wording| &wording.text.summary),
            description: text(|wording| &wording.text.description),
            pushed: wording.as_ref().is_some_and(|wording| wording.is_pushed),
            wording,
        }
    }
}

impl qobject::CommitWording {
    fn save(&self, summary: &QString, description: &QString) {
        if let Some(wording) = self.wording.clone() {
            wording.finish(&summary.to_string(), &description.to_string());
        }
    }
}
