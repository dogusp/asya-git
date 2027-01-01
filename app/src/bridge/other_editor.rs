//! `OtherEditor`: behind "Open in another editor…": the editors on this computer, each for this once. The one for always is in the settings.

use core::pin::Pin;
use std::path::PathBuf;

use asya_for_git_store::Program;
use asya_for_git_system::editors;
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QStringList;

use super::values::texts;
use crate::{asking::Asking, desk, listed, open};

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstringlist.h");
        /// Texts.
        type QStringList = cxx_qt_lib::QStringList;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qproperty(QStringList, names, READ, NOTIFY = shown_changed)]
        #[qproperty(i32, usual, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, loading, READ, NOTIFY = shown_changed)]
        type OtherEditor = super::OtherEditorRust;

        /// Something of it is another than before.
        #[qsignal]
        fn shown_changed(self: Pin<&mut OtherEditor>);

        /// Opens the repository in the editor of a row.
        #[qinvokable]
        fn open(self: &OtherEditor, row: i32);
    }

    impl cxx_qt::Threading for OtherEditor {}
    impl cxx_qt::Initialize for OtherEditor {}
}

/// Behind [`qobject::OtherEditor`].
pub struct OtherEditorRust {
    asking: Asking,
    /// Of the worktree that was open when the dialog opened, whatever is open later.
    folder: Option<PathBuf>,
    found: Vec<String>,
    names: QStringList,
    /// The place of the one that "Open in the editor" takes. -1 if that is a command of the user's own, or none is there.
    usual: i32,
    loading: bool,
}

impl Default for OtherEditorRust {
    fn default() -> Self {
        Self {
            asking: Asking::default(),
            folder: open::repo().map(|repo| repo.folder()),
            found: Vec::new(),
            names: QStringList::default(),
            usual: -1,
            loading: true,
        }
    }
}

/// Which of them is opened without a question: the chosen one, or the first if none was chosen.
fn usual(choice: Option<&Program>, found: &[String]) -> Option<usize> {
    match choice {
        None => (!found.is_empty()).then_some(0),
        Some(Program::Found(name)) => found.iter().position(|known| known == name),
        Some(Program::Own(_)) => None,
    }
}

impl qobject::OtherEditor {
    fn open(&self, row: i32) {
        let name = usize::try_from(row).ok().and_then(|row| self.found.get(row));
        if let (Some(folder), Some(name)) = (&self.folder, name) {
            listed::open_with(folder.clone(), name.clone());
        }
    }
}

impl cxx_qt::Initialize for qobject::OtherEditor {
    fn initialize(self: Pin<&mut Self>) {
        let thread = self.qt_thread();
        let question = async { editors::find().await.into_iter().map(|editor| editor.name).collect::<Vec<_>>() };
        self.rust_mut().asking.ask(thread, question, |mut object, found| {
            {
                let mut this = object.as_mut().rust_mut();
                let place = usual(desk::settings().integrations.editor.as_ref(), &found);
                this.usual = place.and_then(|place| i32::try_from(place).ok()).unwrap_or(-1);
                this.names = texts(found.iter().map(String::as_str));
                this.found = found;
                this.loading = false;
            }
            object.shown_changed();
        });
    }
}

#[cfg(test)]
mod tests {
    use asya_for_git_store::OwnProgram;

    use super::*;

    #[test]
    fn the_usual_one_is_the_one_of_the_menu() {
        let found = ["Boat Editor".to_owned(), "Sail".to_owned()];
        assert_eq!(usual(None, &found), Some(0));
        assert_eq!(usual(None, &[]), None);
        assert_eq!(usual(Some(&Program::Found("Sail".into())), &found), Some(1));
        assert_eq!(usual(Some(&Program::Found("Gone".into())), &found), None);
        assert_eq!(usual(Some(&Program::Own(OwnProgram::new(PathBuf::from("/opt/mast"), String::new()))), &found), None);
    }
}
