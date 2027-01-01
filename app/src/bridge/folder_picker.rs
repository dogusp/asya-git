//! `FolderPicker`: the system's dialog for choosing a folder, for the button beside a field.

use core::pin::Pin;
use std::path::PathBuf;

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;

use crate::{adding, asking::Asking, picking};

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        /// Text.
        type QString = cxx_qt_lib::QString;
    }

    extern "Rust" {
        #[cxx_name = "folderAnswered"]
        fn folder_answered(number: i32, folder: &QString, failed: bool);
    }

    #[namespace = "asyaforgit"]
    unsafe extern "C++" {
        include!("asya-for-git/shims/folders.h");

        #[cxx_name = "askForFolder"]
        fn ask_for_folder(number: i32, title: &QString, start: &QString) -> bool;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qproperty(bool, available, READ, CONSTANT)]
        #[qproperty(bool, failed, READ, NOTIFY)]
        #[qproperty(bool, picking, READ, NOTIFY)]
        type FolderPicker = super::FolderPickerRust;

        /// Asks for a folder. It begins at `start`, or at the nearest folder above that is there.
        #[qinvokable]
        fn pick(self: Pin<&mut FolderPicker>, title: &QString, start: &QString);

        /// This one was chosen.
        #[qsignal]
        fn picked(self: Pin<&mut FolderPicker>, folder: &QString);
    }

    impl cxx_qt::Threading for FolderPicker {}
}

/// Behind [`qobject::FolderPicker`].
pub struct FolderPickerRust {
    asking: Asking,
    available: bool,
    /// The system has no dialog after all: the folder has to be typed.
    failed: bool,
    /// The dialog is open.
    picking: bool,
}

impl Default for FolderPickerRust {
    fn default() -> Self {
        Self { asking: Asking::default(), available: true, failed: false, picking: false }
    }
}

/// From the dialogs of Windows and macOS.
fn folder_answered(number: i32, folder: &QString, failed: bool) {
    let folder = folder.to_string();
    let chosen = Some(PathBuf::from(folder)).filter(|folder| !folder.as_os_str().is_empty());
    picking::answered(number, if failed { Err("The system's dialog for folders could not be opened.".into()) } else { Ok(chosen) });
}

fn open_dialog(number: i32, title: &str, start: &str) -> bool {
    qobject::ask_for_folder(number, &QString::from(title), &QString::from(start))
}

/// The folder or the nearest one above it that is there.
fn nearest(folder: PathBuf) -> PathBuf {
    folder.ancestors().find(|folder| folder.is_dir()).map(PathBuf::from).unwrap_or(folder)
}

impl qobject::FolderPicker {
    fn set_picking(mut self: Pin<&mut Self>, is_open: bool) {
        self.as_mut().rust_mut().picking = is_open;
        self.picking_changed();
    }

    fn pick(mut self: Pin<&mut Self>, title: &QString, start: &QString) {
        // One dialog at a time: the answer of a second one would leave the first open for nobody.
        if self.picking {
            return;
        }
        self.as_mut().set_picking(true);
        let (title, start) = (title.to_string(), start.to_string());
        let start = adding::folder(&start).or_else(|_| adding::folder(&adding::usual_folder())).unwrap_or_default();
        let thread = self.qt_thread();
        let question = picking::folder(open_dialog, title, nearest(start));
        self.rust_mut().asking.ask(thread, question, |mut object, answer| {
            object.as_mut().set_picking(false);
            let failed = answer.is_err();
            if let Err(error) = &answer {
                tracing::warn!(%error, "no dialog for folders");
            }
            if failed != object.failed {
                object.as_mut().rust_mut().failed = failed;
                object.as_mut().failed_changed();
            }
            if let Ok(Some(folder)) = answer {
                object.picked(&QString::from(&folder.display().to_string()));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_begins_where_there_is_a_folder() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(nearest(folder.path().join("a/b")), folder.path());
        assert_eq!(nearest(folder.path().to_owned()), folder.path());
    }
}
