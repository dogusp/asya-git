//! `Preferences`: the settings of the app. What they are and what the names mean is in [`crate::preferences`].

use core::pin::Pin;

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QString, QVariant};

use super::values::object;
use crate::{
    desk::{self, News},
    preferences,
};

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        /// Text.
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qvariant.h");
        /// Any value.
        type QVariant = cxx_qt_lib::QVariant;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_singleton]
        #[qproperty(QVariant, values, READ, NOTIFY = shown_changed)]
        type Preferences = super::PreferencesRust;

        /// One of them is another than before.
        #[qsignal]
        fn shown_changed(self: Pin<&mut Preferences>);

        /// Changes one, at once.
        #[qinvokable]
        fn set(self: &Preferences, name: &QString, value: i32);
    }

    impl cxx_qt::Threading for Preferences {}
    impl cxx_qt::Initialize for Preferences {}
}

/// Behind [`qobject::Preferences`].
#[derive(Default)]
pub struct PreferencesRust {
    /// An object with a number for each name.
    values: QVariant,
}

impl qobject::Preferences {
    fn look_again(mut self: Pin<&mut Self>) {
        let values = preferences::values(&desk::settings());
        self.as_mut().rust_mut().values = object(values.into_iter().map(|(name, value)| (name, QVariant::from(&value))));
        self.shown_changed();
    }

    fn set(&self, name: &QString, value: i32) {
        preferences::set(&name.to_string(), value);
    }
}

impl cxx_qt::Initialize for qobject::Preferences {
    fn initialize(self: Pin<&mut Self>) {
        desk::news().listen(self.qt_thread(), |object, news| {
            if news == News::Look {
                object.look_again();
            }
        });
        self.look_again();
    }
}
