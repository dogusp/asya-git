//! The shell for links and files, and Explorer for folders.

use std::{
    ffi::OsStr,
    os::windows::process::CommandExt as _,
    path::{Path, PathBuf},
    process::Command,
};

use url::Url;

use super::OpenError;
use crate::programs::{StartError, as_the_user_has_it, changed, detach, here::plain};

pub(super) async fn link(address: &Url, _: Option<&str>) -> Result<(), OpenError> {
    shell(address.as_str().into()).await
}

pub(super) async fn file(path: &Path, _: Option<&str>) -> Result<(), OpenError> {
    shell(plain(path)).await
}

pub(super) async fn folder(path: &Path, _: Option<&str>) -> Result<(), OpenError> {
    // With the `\` behind it no program of the same name is meant.
    let folder = shown(path)?;
    explorer(format!("\"{}\\\"", folder.trim_end_matches('\\'))).await
}

pub(super) async fn show(path: &Path, _: Option<&str>) -> Result<(), OpenError> {
    explorer(format!("/select,\"{}\"", shown(path)?)).await
}

/// Asked for `a`, the shell also finds `a.exe` beside it.
pub(super) fn would_run(path: &Path) -> bool {
    path.extension().is_none_or(OsStr::is_empty)
}

async fn shell(what: PathBuf) -> Result<(), OpenError> {
    tokio::task::spawn_blocking(move || opener::open(what)).await.map_err(|error| OpenError::Other(error.to_string()))?.map_err(|error| {
        // `ERROR_NO_ASSOCIATION`
        match &error {
            opener::OpenError::Io(error) if error.raw_os_error() == Some(1155) => OpenError::NoProgram,
            _ => OpenError::Other(error.to_string()),
        }
    })
}

/// The path for Explorer's own way of reading its command line, in which nothing but the quotation mark has a meaning. No path has one.
fn shown(path: &Path) -> Result<String, OpenError> {
    let path = plain(path).to_str().map(|path| path.replace('/', "\\"));
    path.filter(|path| !path.contains('"')).ok_or_else(|| OpenError::Other("Explorer does not take this path".to_owned()))
}

async fn explorer(argument: String) -> Result<(), OpenError> {
    let windows = std::env::var_os("SystemRoot").map(PathBuf::from).filter(|root| root.is_absolute()).ok_or(OpenError::NoProgram)?;
    let mut command = Command::new(windows.join("explorer.exe"));
    as_the_user_has_it(&mut command, changed());
    match detach(command.raw_arg(argument).current_dir(&windows)).await {
        // It always ends with an error, as it gives the work to the Explorer that runs already.
        Ok(()) | Err(StartError::Ended(_)) => Ok(()),
        Err(StartError::NoProgram(_)) => Err(OpenError::NoProgram),
        Err(error) => Err(OpenError::Other(error.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explorer_gets_paths_it_can_read() {
        assert_eq!(shown(Path::new(r"\\?\C:\a b,c/d")).unwrap(), r"C:\a b,c\d");
        assert!(shown(Path::new("C:\\a\"b")).is_err());
    }

    #[test]
    fn a_name_without_an_ending_could_be_a_program() {
        assert!(would_run(Path::new(r"C:\a\Makefile")));
        assert!(!would_run(Path::new(r"C:\a\b.txt")));
    }
}
