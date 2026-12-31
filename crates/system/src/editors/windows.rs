//! Editors on Windows, known by what their installers wrote to the registry.

use std::path::{Path, PathBuf};

use super::{Editor, installed::choose};
use crate::programs::here::installed;

pub(super) fn find() -> Vec<Editor> {
    choose(&installed(), |path| Path::new(path).is_file())
        .into_iter()
        .map(|(name, path)| Editor { name: name.to_owned(), path: PathBuf::from(path) })
        .collect()
}
