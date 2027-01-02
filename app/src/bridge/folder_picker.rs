//! `FolderPicker`: the system's dialog for choosing a folder or a program, for the button beside a field.

use core::pin::Pin;
use std::path::PathBuf;

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;

use crate::{
    adding,
    asking::Asking,
    picking::{self, Wanted},
};

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        /// Text.
        type QString = cxx_qt_lib::QString;
    }

    extern "Rust" {
        #[cxx_name = "pathAnswered"]
        fn path_answered(number: i32, path: &QString, failed: bool);
    }

    #[namespace = "asyaforgit"]
    unsafe extern "C++" {
        include!("asya-for-git/shims/folders.h");

        #[cxx_name = "askForPath"]
        fn ask_for_path(number: i32, is_program: bool, title: &QString, start: &QString) -> bool;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qproperty(bool, available, READ, CONSTANT)]
        #[qproperty(bool, has_programs, READ, CONSTANT)]
        #[qproperty(bool, failed, READ, NOTIFY)]
        #[qproperty(bool, picking, READ, NOTIFY)]
        type FolderPicker = super::FolderPickerRust;

        /// Asks for a folder. It begins at `start`, or at the nearest folder above that is there.
        #[qinvokable]
        fn pick(self: Pin<&mut FolderPicker>, title: &QString, start: &QString);

        /// Asks for a program, as `pick` does for a folder. Only where `hasPrograms` says so.
        #[qinvokable]
        fn pick_program(self: Pin<&mut FolderPicker>, title: &QString, start: &QString);

        /// This one was chosen.
        #[qsignal]
        fn picked(self: Pin<&mut FolderPicker>, path: &QString);
    }

    impl cxx_qt::Threading for FolderPicker {}
}

/// Behind [`qobject::FolderPicker`].
#[allow(clippy::struct_excessive_bools, reason = "they are the properties that QML reads, one by one")]
pub struct FolderPickerRust {
    asking: Asking,
    available: bool,
    /// A program that is chosen can be started. In a Flatpak it is not seen as it is at the host, where it would run.
    has_programs: bool,
    /// The system has no dialog after all: the path has to be typed.
    failed: bool,
    /// The dialog is open.
    picking: bool,
}

impl Default for FolderPickerRust {
    fn default() -> Self {
        Self { asking: Asking::default(), available: true, has_programs: !asya_for_git_system::is_flatpak(), failed: false, picking: false }
    }
}

/// From the dialogs of Windows and macOS.
fn path_answered(number: i32, path: &QString, failed: bool) {
    let chosen = Some(PathBuf::from(path.to_string())).filter(|path| !path.as_os_str().is_empty());
    picking::answered(number, if failed { Err("The system's dialog could not be opened.".into()) } else { Ok(chosen) });
}

fn open_dialog(number: i32, wanted: Wanted, title: &str, start: &str) -> bool {
    qobject::ask_for_path(number, wanted == Wanted::Program, &QString::from(title), &QString::from(start))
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

    fn pick(self: Pin<&mut Self>, title: &QString, start: &QString) {
        self.ask(Wanted::Folder, title, start);
    }

    fn pick_program(self: Pin<&mut Self>, title: &QString, start: &QString) {
        self.ask(Wanted::Program, title, start);
    }

    fn ask(mut self: Pin<&mut Self>, wanted: Wanted, title: &QString, start: &QString) {
        // One dialog at a time: the answer of a second one would leave the first open for nobody.
        if self.picking {
            return;
        }
        self.as_mut().set_picking(true);
        let (title, start) = (title.to_string(), start.to_string());
        let start = adding::folder(&start).or_else(|_| adding::folder(&adding::usual_folder())).unwrap_or_default();
        let thread = self.qt_thread();
        let question = picking::ask(open_dialog, wanted, title, nearest(start));
        self.rust_mut().asking.ask(thread, question, |mut object, answer| {
            object.as_mut().set_picking(false);
            let failed = answer.is_err();
            if let Err(error) = &answer {
                tracing::warn!(%error, "no dialog to choose with");
            }
            if failed != object.failed {
                object.as_mut().rust_mut().failed = failed;
                object.as_mut().failed_changed();
            }
            if let Ok(Some(path)) = answer {
                object.picked(&QString::from(&path.display().to_string()));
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
        std::fs::write(folder.path().join("git"), "").unwrap();
        assert_eq!(nearest(folder.path().join("git")), folder.path(), "beside the program that is used");
    }
}
