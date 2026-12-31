//! Paths of Windows: UTF-16 whose halves need not fit together.

use std::{
    ffi::OsString,
    os::windows::ffi::{OsStrExt as _, OsStringExt as _},
    path::{Path, PathBuf},
};

use super::Raw;

pub(super) fn raw(path: &Path) -> Raw {
    match path.to_str() {
        Some(text) => Raw::Text(text.to_owned()),
        None => Raw::Wide { wide: path.as_os_str().encode_wide().collect() },
    }
}

pub(super) fn path(raw: Raw) -> Option<PathBuf> {
    match raw {
        Raw::Text(text) => Some(text.into()),
        Raw::Wide { wide } => Some(OsString::from_wide(&wide).into()),
        Raw::Bytes { .. } => None,
    }
}

#[cfg(test)]
pub(super) fn no_text() -> PathBuf {
    OsString::from_wide(&[0x43, 0x3a, 0x5c, 0xd800, 0x61]).into()
}
