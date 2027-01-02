//! macOS: what Finder and the Dock start has the `PATH` `/usr/bin:/bin:/usr/sbin:/sbin`, whatever the user's shell says. So the shell is asked, as GitHub
//! Desktop and VS Code do.

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use tokio::{process::Command, time::timeout};

use super::shell;

/// How long the shell may take. Start files with nvm and the like need a second or two after the computer was started; VS Code waits as long.
const PATIENCE: Duration = Duration::from_secs(10);
/// How long the account database may take: that of a company can be in the network.
const ACCOUNT_PATIENCE: Duration = Duration::from_secs(3);
/// The shell of every account since macOS 10.15.
const USUAL: &str = "/bin/zsh";

pub(super) async fn ask() -> Option<OsString> {
    // Every terminal sets it, and nothing else does: then the `PATH` is that of the shell already, perhaps with something that only this one has.
    if std::env::var_os("TERM").is_some_and(|term| !term.is_empty()) {
        tracing::debug!("started from a terminal, so the shell is not asked");
        return None;
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).filter(|home| home.is_dir()).unwrap_or_else(|| "/".into());
    let shell = shell_of_the_user().await;
    match shell::ask(&shell, &home, PATIENCE).await {
        Ok(path) => {
            tracing::info!("the PATH is that of the user's shell");
            Some(path)
        }
        Err(error) => {
            tracing::warn!(%error, "the PATH stays as it is: programs of Homebrew, nvm and the like may not be found");
            None
        }
    }
}

/// From the account database: `SHELL` can be that of another shell above us, or of the last sign-in.
async fn shell_of_the_user() -> PathBuf {
    let mut id = Command::new("/usr/bin/id");
    // As a line of `/etc/passwd`, of whoever runs this.
    id.arg("-P").stdin(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true);
    let of_account = match timeout(ACCOUNT_PATIENCE, id.output()).await {
        Ok(Ok(answer)) => shell::of_account(&answer.stdout),
        _ => None,
    };
    let of_session = || std::env::var_os("SHELL").map(PathBuf::from);
    let is_there = |shell: &PathBuf| shell.is_absolute() && shell.is_file();
    of_account.filter(is_there).or_else(|| of_session().filter(is_there)).unwrap_or_else(|| Path::new(USUAL).to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_shell_of_this_account_answers() {
        let shell = shell_of_the_user().await;
        assert!(shell.is_absolute() && shell.is_file(), "{}", shell.display());
        let path = shell::ask(&shell, Path::new("/"), PATIENCE).await.unwrap();
        assert!(std::env::split_paths(&path).any(|folder| folder == Path::new("/usr/bin")), "{}", path.display());
    }
}
