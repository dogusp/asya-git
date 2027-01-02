//! Windows: the installer does it, and takes it back when the app is removed.

use std::{
    future::{Ready, ready},
    path::PathBuf,
};

use super::NotInstalled;

pub(super) const OFFERED: bool = false;

pub(super) fn install() -> Ready<Result<PathBuf, NotInstalled>> {
    ready(Err(NotInstalled::OfThePackage))
}
