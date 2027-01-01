//! `AboutApp`: the version, and the licences of the app and of what it brings along as files.

use cxx_qt_lib::{QString, QStringList};

use super::values::texts;
use crate::{desk, notices};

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
        type AboutApp = super::AboutAppRust;

        /// The text of one of `licences`.
        #[qinvokable]
        fn text(self: &AboutApp, licence: i32) -> QString;

        /// Opens the page with the source code.
        #[qinvokable]
        fn open_source(self: &AboutApp);
    }
}

const LICENCES: [(&str, &str); 2] = [
    ("Asya for Git: GNU GPL 3 or later", include_str!("../../../LICENSE")),
    ("Ubuntu Sans and Ubuntu Sans Mono: Ubuntu Font Licence 1.0", include_str!("../../resources/fonts/LICENCE.txt")),
];

/// Behind [`qobject::AboutApp`].
pub struct AboutAppRust {
    version: QString,
    licences: QStringList,
}

impl Default for AboutAppRust {
    fn default() -> Self {
        Self { version: QString::from(env!("CARGO_PKG_VERSION")), licences: texts(LICENCES.iter().map(|(name, _)| *name)) }
    }
}

impl qobject::AboutApp {
    fn text(&self, licence: i32) -> QString {
        usize::try_from(licence).ok().and_then(|place| LICENCES.get(place)).map_or_else(QString::default, |(_, text)| QString::from(*text))
    }

    fn open_source(&self) {
        desk::spawn(async {
            if let Err(error) = asya_for_git_system::open::link(env!("CARGO_PKG_REPOSITORY"), None).await {
                notices::trouble("The page could not be opened.", &error.to_string());
            }
        });
    }
}
