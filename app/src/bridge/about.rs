//! `AboutApp`: the version and whether there is a newer one, and the licences of the app and of what it brings along as files.

use core::pin::Pin;
use std::{
    fs,
    path::{Path, PathBuf},
};

use asya_for_git_core::NewVersion;
use asya_for_git_model::Failure;
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QString, QStringList};

use super::values::texts;
use crate::{asking::Asking, open, pages, signing};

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
        #[qproperty(QString, version, READ, CONSTANT)]
        #[qproperty(QStringList, licences, READ, CONSTANT)]
        #[qproperty(QString, news, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, newer, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, looking, READ, NOTIFY = shown_changed)]
        type AboutApp = super::AboutAppRust;

        /// Something of it is another than before.
        #[qsignal]
        fn shown_changed(self: Pin<&mut AboutApp>);

        /// Asks whether there is a newer version. What comes of it is in `news`.
        #[qinvokable]
        fn look_now(self: Pin<&mut AboutApp>);

        /// Opens the page of the newer version.
        #[qinvokable]
        fn open_newer(self: &AboutApp);

        /// The text of one of `licences`.
        #[qinvokable]
        fn text(self: &AboutApp, licence: i32) -> QString;

        /// Opens the page with the source code.
        #[qinvokable]
        fn open_source(self: &AboutApp);
    }

    impl cxx_qt::Threading for AboutApp {}
}

/// What is inside of the program in every build.
const INSIDE: [(&str, &str); 2] = [
    ("Asya for Git: GNU GPL 3 or later", include_str!("../../../LICENSE")),
    ("Ubuntu Sans and Ubuntu Sans Mono: Ubuntu Font Licence 1.0", include_str!("../../resources/fonts/LICENCE.txt")),
];

/// What a package has beside the program (`packaging/licences.py`); each system has some of them. The list of the crates is known only when a package is
/// made, and hundreds of kilobytes are not kept in memory for a window that few open.
const BESIDE: [(&str, &str); 9] = [
    (RUST, "rust-libraries.txt"),
    ("Qt: GNU LGPL 3", "qt/LGPL-3.0-only.txt"),
    ("Git: GNU GPL 2", "git/COPYING.txt"),
    ("Git and its parts", "git/parts-of-MinGit.txt"),
    ("Git LFS: MIT License", "git-lfs/LICENSE.md"),
    ("Libraries from Rocky Linux", "libraries.txt"),
    ("ICU", "ICU.txt"),
    ("libfuse: GNU LGPL 2.1", "runtime/libfuse.txt"),
    ("Where the source of all this is", "SOURCES.txt"),
];

const RUST: &str = "Rust libraries";

/// For a program that was built from the source and not packaged.
const NO_LIST: &str = "This Asya for Git was built from its source and has no list of the libraries in it. The packages have one. With the source, this makes it:\n\n\
    python3 packaging/licences.py crates <folder> <target of Rust>\n";

/// Where a package keeps the texts, seen from the folder of the program: Windows, Linux, macOS, Flatpak.
fn folder_of(program: &Path) -> Option<PathBuf> {
    let here = program.parent()?;
    let own = format!("../share/licenses/{}", asya_for_git_system::APP_ID);
    ["licences", "../licences", "../Resources/licences", own.as_str()]
        .into_iter()
        .map(|place| here.join(place))
        .find(|folder| folder.join("rust-libraries.txt").is_file())
}

enum Text {
    Inside(&'static str),
    Beside(PathBuf),
}

impl Text {
    fn read(&self) -> String {
        match self {
            Self::Inside(text) => (*text).to_owned(),
            // Some authors' names are in an old encoding.
            Self::Beside(file) => match fs::read(file) {
                Ok(text) => String::from_utf8_lossy(&text).into_owned(),
                Err(_) => format!("This text can't be read. It should be in {}.", file.display()),
            },
        }
    }
}

/// Every licence there is to show, with its name.
fn licences(folder: Option<&Path>) -> Vec<(&'static str, Text)> {
    let inside = INSIDE.iter().map(|&(name, text)| (name, Text::Inside(text)));
    let Some(folder) = folder else { return inside.chain([(RUST, Text::Inside(NO_LIST))]).collect() };
    let beside = BESIDE.iter().map(|&(name, file)| (name, folder.join(file))).filter(|(_, file)| file.is_file());
    inside.chain(beside.map(|(name, file)| (name, Text::Beside(file)))).collect()
}

/// Behind [`qobject::AboutApp`].
pub struct AboutAppRust {
    version: QString,
    licences: QStringList,
    /// In the order of `licences`.
    shown: Vec<(&'static str, Text)>,
    asking: Asking,
    /// What came of looking, as a sentence.
    news: QString,
    newer: bool,
    looking: bool,
    page: String,
}

impl Default for AboutAppRust {
    fn default() -> Self {
        let program = std::env::current_exe().ok();
        let shown = licences(program.as_deref().and_then(folder_of).as_deref());
        Self {
            version: QString::from(env!("CARGO_PKG_VERSION")),
            licences: texts(shown.iter().map(|(name, _)| *name)),
            shown,
            asking: Asking::default(),
            news: QString::default(),
            newer: false,
            looking: false,
            page: String::new(),
        }
    }
}

impl qobject::AboutApp {
    fn text(&self, licence: i32) -> QString {
        usize::try_from(licence)
            .ok()
            .and_then(|place| self.shown.get(place))
            .map_or_else(QString::default, |(_, text)| QString::from(&text.read()))
    }

    fn look_now(mut self: Pin<&mut Self>) {
        let Some(core) = open::core().filter(|_| !self.looking) else { return };
        {
            let mut this = self.as_mut().rust_mut();
            this.looking = true;
            this.news = QString::default();
        }
        self.as_mut().shown_changed();
        let thread = self.qt_thread();
        self.rust_mut().asking.ask(thread, async move { core.new_version(true).await }, |mut object, answer| {
            {
                let mut this = object.as_mut().rust_mut();
                this.looking = false;
                this.news = QString::from(&told(&answer));
                this.page = answer.ok().flatten().map(|version| version.page).unwrap_or_default();
                this.newer = !this.page.is_empty();
            }
            object.shown_changed();
        });
    }

    fn open_newer(&self) {
        if self.newer {
            pages::show(self.page.clone());
        }
    }

    fn open_source(&self) {
        pages::show(pages::SOURCE.to_owned());
    }
}

fn told(answer: &Result<Option<NewVersion>, Failure>) -> String {
    match answer {
        Ok(Some(version)) => format!("Version {} is there.", version.name),
        Ok(None) => "This is the newest version.".to_owned(),
        Err(failure) => signing::sentence(failure),
    }
}

#[cfg(test)]
mod tests {
    use asya_for_git_model::FailureKind;

    use super::*;

    #[test]
    fn every_answer_is_a_sentence() {
        let newer = NewVersion { name: "1.2.0".into(), page: "https://git.example/1.2.0".into() };
        assert_eq!(told(&Ok(Some(newer))), "Version 1.2.0 is there.");
        for answer in [Ok(None), Err(Failure::new(FailureKind::Offline))] {
            assert!(told(&answer).ends_with('.'));
        }
    }

    #[test]
    fn a_package_shows_what_lies_beside_it() {
        for (program, place) in [
            ("asya-for-git.exe", "licences".to_owned()),
            ("bin/asya-for-git", "licences".to_owned()),
            ("Contents/MacOS/asya-for-git", "Contents/Resources/licences".to_owned()),
            ("bin/asya-for-git", format!("share/licenses/{}", asya_for_git_system::APP_ID)),
        ] {
            let root = tempfile::tempdir().unwrap();
            let program = root.path().join(program);
            fs::create_dir_all(program.parent().unwrap()).unwrap();
            assert_eq!(folder_of(&program), None);
            let folder = root.path().join(place);
            fs::create_dir_all(folder.join("qt")).unwrap();
            fs::write(folder.join("rust-libraries.txt"), b"one 1.0.0 by Bj\xf6rn").unwrap();
            fs::write(folder.join("qt/LGPL-3.0-only.txt"), "lesser").unwrap();
            let found = licences(folder_of(&program).as_deref());
            assert_eq!(found.iter().map(|(name, _)| *name).skip(INSIDE.len()).collect::<Vec<_>>(), [RUST, "Qt: GNU LGPL 3"]);
            assert_eq!(found[INSIDE.len()].1.read(), "one 1.0.0 by Bj\u{fffd}rn");
            fs::remove_file(folder.join("qt/LGPL-3.0-only.txt")).unwrap();
            assert!(found[INSIDE.len() + 1].1.read().starts_with("This text can't be read."));
        }
    }

    #[test]
    fn a_build_from_source_says_how_the_list_is_made() {
        let found = licences(None);
        assert_eq!(found.len(), INSIDE.len() + 1);
        assert!(found.iter().all(|(_, text)| !text.read().is_empty()));
        assert!(found[INSIDE.len()].1.read().contains("packaging/licences.py crates"));
    }
}
