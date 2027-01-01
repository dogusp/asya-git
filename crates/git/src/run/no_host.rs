//! Only Linux has Flatpak. No value of these types exists here, so nothing of this ever runs.

use std::{
    future::Ready,
    io,
    path::{Path, PathBuf},
};

use process_wrap::tokio::ChildWrapper;
use tokio::process::Command;

use super::{
    Look,
    process::{Launch, LaunchError},
};

#[derive(Debug, Clone)]
pub(crate) enum Host {}

pub(crate) enum Far {}

impl Host {
    pub(crate) fn of_this_sandbox() -> Option<Self> {
        None
    }

    pub(crate) fn silent(&self) -> usize {
        match *self {}
    }

    pub(crate) fn look(&self) -> Ready<Result<Look, LaunchError>> {
        match *self {}
    }

    pub(crate) fn hooks(&self, _folder: &Path) -> Ready<io::Result<Vec<(PathBuf, Option<String>)>>> {
        match *self {}
    }

    pub(crate) fn differs<'f>(&self, _folders: &[&'f Path]) -> Ready<io::Result<Option<&'f Path>>> {
        match *self {}
    }

    pub(crate) fn name_of(&self, _file: &Path) -> PathBuf {
        match *self {}
    }

    pub(crate) fn command(&self, _launch: &Launch) -> io::Result<(Command, Far)> {
        match *self {}
    }
}

impl Far {
    pub(crate) fn ask_to_end(&self, _spawn: &dyn ChildWrapper) -> bool {
        match *self {}
    }

    pub(crate) fn ended(&mut self) -> Ready<io::Result<()>> {
        match *self {}
    }

    pub(crate) fn is_silent(&mut self) {
        match *self {}
    }

    pub(crate) fn ask_by_the_host(&mut self) -> Ready<()> {
        match *self {}
    }

    pub(crate) fn end_hard(&mut self) -> Ready<bool> {
        match *self {}
    }

    pub(crate) fn code(&self, _said: &[u8]) -> io::Result<Option<i32>> {
        match *self {}
    }
}
