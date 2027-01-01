//! The image providers `avatar` and `changed`, whose drawing is in `shims/pictures.cpp`.

use cxx_qt_lib::{QByteArray, QString};

#[cxx_qt::bridge]
pub mod ffi {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        /// Text.
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qbytearray.h");
        /// Bytes.
        type QByteArray = cxx_qt_lib::QByteArray;
    }

    extern "Rust" {
        #[cxx_name = "pictureBytes"]
        fn picture_bytes(name: &QString) -> QByteArray;

        #[cxx_name = "changedBytes"]
        fn changed_bytes(name: &QString) -> QByteArray;
    }
}

/// Called on a thread of Qt's own. Empty for none.
fn picture_bytes(name: &QString) -> QByteArray {
    crate::pictures::bytes(&name.to_string()).map(|bytes| QByteArray::from(&*bytes)).unwrap_or_default()
}

/// The same for a side of a picture that is compared.
fn changed_bytes(name: &QString) -> QByteArray {
    crate::diff::pictures::bytes(&name.to_string()).map(|bytes| QByteArray::from(&*bytes)).unwrap_or_default()
}
