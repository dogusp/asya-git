//! Linux: the package has it.

use std::{
    future::{Ready, ready},
    path::PathBuf,
};

use super::NotInstalled;

pub(super) const OFFERED: bool = false;

pub(super) fn install() -> Ready<Result<PathBuf, NotInstalled>> {
    ready(Err(NotInstalled::OfThePackage))
}
