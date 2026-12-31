//! Paths of Linux and macOS: any bytes.

use std::{
    ffi::OsString,
    os::unix::ffi::{OsStrExt as _, OsStringExt as _},
    path::{Path, PathBuf},
};

use super::Raw;

pub(super) fn raw(path: &Path) -> Raw {
    Raw::from_bytes(path.as_os_str().as_bytes())
}

pub(super) fn path(raw: Raw) -> Option<PathBuf> {
    raw.into_bytes().map(|bytes| OsString::from_vec(bytes).into())
}

#[cfg(test)]
pub(super) fn no_text() -> PathBuf {
    OsString::from_vec(b"/home/mara/\xff\xfe".to_vec()).into()
}
