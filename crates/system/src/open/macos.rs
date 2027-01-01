//! The Mac's workspace, which is what the Finder itself uses.
#![allow(clippy::unused_async, reason = "the same interface waits on another system")]

use std::{os::unix::fs::PermissionsExt as _, path::Path};

use objc2::rc::Retained;
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSArray, NSString, NSURL};
use url::Url;

use super::OpenError;

pub(super) async fn link(address: &Url, _: Option<&str>) -> Result<(), OpenError> {
    let url = NSURL::URLWithString(&NSString::from_str(address.as_str())).ok_or(OpenError::NotALink)?;
    open(&url)
}

pub(super) async fn file(path: &Path, _: Option<&str>) -> Result<(), OpenError> {
    open(&*url(path)?)
}

pub(super) async fn folder(path: &Path, activation: Option<&str>) -> Result<(), OpenError> {
    // A folder that is an app, or the document of one, would be opened by it.
    if is_package(path) { show(path, activation).await } else { open(&*url(path)?) }
}

pub(super) async fn show(path: &Path, _: Option<&str>) -> Result<(), OpenError> {
    NSWorkspace::sharedWorkspace().activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[url(path)?]));
    Ok(())
}

/// A file that may run and has no program of its own is started in Terminal.
pub(super) fn would_run(path: &Path) -> bool {
    is_package(path) || path.metadata().is_ok_and(|found| found.permissions().mode() & 0o111 != 0)
}

fn is_package(path: &Path) -> bool {
    path.to_str().is_none_or(|path| NSWorkspace::sharedWorkspace().isFilePackageAtPath(&NSString::from_str(path)))
}

fn url(path: &Path) -> Result<Retained<NSURL>, OpenError> {
    NSURL::from_file_path(path).ok_or_else(|| OpenError::Other("macOS does not take this path".to_owned()))
}

fn open(url: &NSURL) -> Result<(), OpenError> {
    if NSWorkspace::sharedWorkspace().openURL(url) { Ok(()) } else { Err(OpenError::NoProgram) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_mac_would_start_is_known() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("a.txt");
        std::fs::write(&file, "x").unwrap();
        assert!(!would_run(&file));
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(would_run(&file));
        let app = folder.path().join("A.app");
        std::fs::create_dir(&app).unwrap();
        assert!(would_run(&app));
    }
}
