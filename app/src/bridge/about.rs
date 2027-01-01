//! `AboutApp`: the version and whether there is a newer one, and the licences of the app and of what it brings along as files.

use core::pin::Pin;

use asya_for_git_core::NewVersion;
use asya_for_git_model::Failure;
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QString, QStringList};

use super::values::texts;
use crate::{asking::Asking, desk, notices, open, signing};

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

const LICENCES: [(&str, &str); 2] = [
    ("Asya for Git: GNU GPL 3 or later", include_str!("../../../LICENSE")),
    ("Ubuntu Sans and Ubuntu Sans Mono: Ubuntu Font Licence 1.0", include_str!("../../resources/fonts/LICENCE.txt")),
];

/// Behind [`qobject::AboutApp`].
pub struct AboutAppRust {
    version: QString,
    licences: QStringList,
    asking: Asking,
    /// What came of looking, as a sentence.
    news: QString,
    newer: bool,
    looking: bool,
    page: String,
}

impl Default for AboutAppRust {
    fn default() -> Self {
        Self {
            version: QString::from(env!("CARGO_PKG_VERSION")),
            licences: texts(LICENCES.iter().map(|(name, _)| *name)),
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
        usize::try_from(licence).ok().and_then(|place| LICENCES.get(place)).map_or_else(QString::default, |(_, text)| QString::from(*text))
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
            open_page(self.page.clone());
        }
    }

    fn open_source(&self) {
        open_page(env!("CARGO_PKG_REPOSITORY").to_owned());
    }
}

fn open_page(address: String) {
    desk::spawn(async move {
        if let Err(error) = asya_for_git_system::open::link(&address, None).await {
            notices::trouble("The page could not be opened.", &error.to_string());
        }
    });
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
}
