//! Finding `git` and starting it. No other module of the app starts it.

mod command;
mod environment;
#[cfg(target_os = "linux")]
mod host;
#[cfg(not(target_os = "linux"))]
#[path = "run/no_host.rs"]
mod host;
mod left;
mod live;
mod process;
mod progress;

use std::{
    env,
    ffi::{OsStr, OsString},
    fmt, io,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use asya_for_git_model::{Failure, FailureKind};

pub(crate) use command::{Argument, Command, Folder, NO_FOUND_BARE, Raw, Words};
pub use environment::Asking;
pub(crate) use environment::Named;
use host::Host;
pub(crate) use left::SPACE;
pub(crate) use process::{End, Output};
use process::{LaunchError, system};

/// The oldest version with everything the engine uses: `merge-tree --write-tree` and `cat-file -z` came with 2.38, `worktree list -z` with 2.36, and
/// Debian 12 has 2.39.
const OLDEST: Version = Version { major: 2, minor: 39, patch: 0 };

/// The name of the alias below.
pub(crate) const SSH_VERSION: &str = "ssh-version";
/// Asks the `ssh` that git would start, looked for in the order of `connect.c`. It is a command of git, so the shell and the `ssh` are those of git, also
/// where neither stands in `PATH`, as on Windows. `core.sshCommand` and `GIT_SSH_COMMAND` are lines for a shell, `GIT_SSH` is a program.
const SSH_VERSION_ALIAS: &str = "alias.ssh-version=!if [ -n \"$GIT_SSH_COMMAND\" ]; then eval \"$GIT_SSH_COMMAND -V\"; \
    elif own=$(git config --get core.sshCommand); then eval \"$own -V\"; \
    elif [ -n \"$GIT_SSH\" ]; then \"$GIT_SSH\" -V; else ssh -V; fi";
/// A wrapper around `ssh` may wait for something.
const SSH_PATIENCE: Duration = Duration::from_secs(5);

/// The version of `git`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    /// `2` of 2.39.5
    pub major: u32,
    /// `39` of 2.39.5
    pub minor: u32,
    /// `5` of 2.39.5
    pub patch: u32,
}

impl Version {
    /// Reads `git version 2.39.5 (Apple Git-154)` or `git version 2.47.1.windows.1`.
    fn parse(answer: &[u8]) -> Option<Self> {
        let words = std::str::from_utf8(answer).ok()?.strip_prefix("git version ")?;
        let mut numbers = words.split_whitespace().next()?.split('.').map(|part| {
            let digits = part.find(|c: char| !c.is_ascii_digit()).unwrap_or(part.len());
            part[..digits].parse::<u32>().ok()
        });
        Some(Self { major: numbers.next()??, minor: numbers.next()??, patch: numbers.next().flatten().unwrap_or(0) })
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// Which `git`, and where it finds its own parts. All of it is empty for the one of the system; the one that comes with the app on Windows and macOS
/// was built for another folder and has to be told.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Install {
    /// The program. None: the first one in `PATH`.
    pub program: Option<PathBuf>,
    /// Its other programs (`GIT_EXEC_PATH`).
    pub parts: Option<PathBuf>,
    /// What a new repository starts with (`GIT_TEMPLATE_DIR`).
    pub templates: Option<PathBuf>,
    /// The certificates it trusts (`GIT_SSL_CAINFO`).
    pub certificates: Option<PathBuf>,
    /// The configuration of the system (`GIT_CONFIG_SYSTEM`).
    pub system_config: Option<PathBuf>,
    /// The user's configuration, if it is not the usual one (`GIT_CONFIG_GLOBAL`). Tests shut the real one out with it.
    pub global_config: Option<PathBuf>,
    /// What the app changed in its own environment, as the user has it: a value, or none if there is no such variable. Hooks, filters and editors that git
    /// starts are the user's programs and see it so. What this crate sets or takes out itself stays above it.
    pub of_the_user: Vec<(String, Option<OsString>)>,
}

/// The `git` program. Copies are cheap.
#[derive(Debug, Clone)]
pub struct Git {
    found: Arc<Program>,
}

#[derive(Debug)]
struct Program {
    path: PathBuf,
    version: Version,
    install: Install,
    /// Where it runs, if not here.
    host: Option<Host>,
    /// The variables of the user's session there, as far as they matter here.
    session: Vec<(&'static str, OsString)>,
}

/// The hooks of a folder, each with the hash of what it is, if it leads to something.
pub(crate) type Hooks = Vec<(PathBuf, Option<String>)>;

/// What the host says before anything else runs there.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Look {
    /// The `git` in the `PATH` of the user's session.
    git: Option<PathBuf>,
    session: Vec<(&'static str, OsString)>,
}

impl Git {
    /// Finds the program and asks it for its version. In a Flatpak it is that of the host, and everything runs there. A program that
    /// was named is the only one tried: another one in its place would surprise.
    ///
    /// # Errors
    /// `GitMissing` or `GitTooOld`; `Unknown` if the program is something else.
    pub async fn find(mut install: Install) -> Result<Self, Failure> {
        let host = Host::of_this_sandbox();
        if host.is_none() {
            let of_the_user = environment::path_of_the_user().await;
            install.has_whole_path(of_the_user, env::var_os("PATH"));
        }
        Self::find_at(host, install).await
    }

    async fn find_at(host: Option<Host>, mut install: Install) -> Result<Self, Failure> {
        let look = if let Some(host) = &host {
            // What the app changed is the environment of the sandbox. At the host the session is as the user has it.
            install.of_the_user.clear();
            host.look().await.map_err(|error| not_run(Path::new("/bin/sh"), &error))?
        } else {
            let path = install.path().map_or_else(|| env::var_os("PATH").unwrap_or_default(), OsStr::to_owned);
            Look { git: in_path(&path), session: Vec::new() }
        };
        let path = match &install.program {
            Some(chosen) if host.is_none() && system::is_program(chosen) => chosen.clone(),
            // Only the host can say what is a program there, and it does below.
            Some(chosen) if host.is_some() && chosen.is_absolute() => chosen.clone(),
            Some(chosen) => return Err(Failure::with_details(FailureKind::GitMissing, chosen.display().to_string())),
            None => look.git.ok_or_else(|| Failure::new(FailureKind::GitMissing))?,
        };
        let program =
            |version| Program { path: path.clone(), version, install: install.clone(), host: host.clone(), session: look.session.clone() };
        let asked = Self { found: Arc::new(program(OLDEST)) };
        let answer = asked.command("version").done().await?.stdout;
        let version =
            Version::parse(&answer).ok_or_else(|| Failure::with_details(FailureKind::Unknown, format!("{} is not Git", path.display())))?;
        if version < OLDEST {
            return Err(Failure::new(FailureKind::GitTooOld(version.to_string())));
        }
        Ok(Self { found: Arc::new(program(version)) })
    }

    /// Its version.
    #[must_use]
    pub fn version(&self) -> Version {
        self.found.version
    }

    /// The program itself.
    #[must_use]
    pub fn program(&self) -> &Path {
        &self.found.path
    }

    /// What a file of the app is called where git runs: in a Flatpak the host has another name for it, and the helper has to be named to git by that one, in
    /// [`Asking`] and its settings. It can change while the app runs, so ask before each run. Everywhere else, and for every other file, it is the same name.
    #[must_use]
    pub fn name_of(&self, file: &Path) -> PathBuf {
        self.found.host.as_ref().map_or_else(|| file.to_path_buf(), |host| host.name_of(file))
    }

    /// How many runs of git at the host do not answer: whoever started them is gone, or they go on although they were told to end. They may still write, so what
    /// waits for them goes on waiting, and for the user it is time to hear of it. It falls again when they have ended. Always 0 outside of a Flatpak.
    #[must_use]
    pub fn unanswered(&self) -> usize {
        self.found.host.as_ref().map_or(0, Host::silent)
    }

    /// What the `ssh` that git starts outside of any repository says about its version. None if it says nothing.
    pub async fn ssh_version(&self) -> Option<String> {
        self.ssh_version_of(self.command(SSH_VERSION)).await
    }

    pub(crate) async fn ssh_version_of(&self, command: Command) -> Option<String> {
        let output = tokio::time::timeout(SSH_PATIENCE, command.setting(SSH_VERSION_ALIAS).done()).await.ok()?.ok()?;
        // OpenSSH writes it into the error output, others may not.
        let said = [output.stderr, output.stdout].concat();
        Some(String::from_utf8_lossy(&said).trim().to_owned()).filter(|said| !said.is_empty())
    }

    pub(crate) fn command(&self, name: &'static str) -> Command {
        Command::new(self.clone(), name)
    }

    /// The computer where git runs, if it is not in the sandbox with us.
    pub(crate) fn host(&self) -> Option<&Host> {
        self.found.host.as_ref()
    }

    /// A variable as the user has it where git runs. At the host only those that it was asked for are known.
    fn variable(&self, name: &str) -> Option<OsString> {
        match &self.found.host {
            Some(_) => self.found.session.iter().find(|(known, _)| *known == name).map(|(_, value)| value.clone()),
            None => env::var_os(name),
        }
    }

    fn install(&self) -> &Install {
        &self.found.install
    }
}

/// The first `git` in the folders of `PATH`. Folders that are not absolute are passed over: they would mean another one wherever we stand, also one inside
/// a stranger's repository.
fn in_path(folders: &std::ffi::OsStr) -> Option<PathBuf> {
    let name = format!("git{}", env::consts::EXE_SUFFIX);
    env::split_paths(folders).filter(|folder| folder.is_absolute()).map(|folder| folder.join(&name)).find(|file| system::is_program(file))
}

/// Whether the system would start this file.
pub(crate) fn is_program(file: &Path) -> bool {
    system::is_program(file)
}

/// Why there is no answer of a program.
fn not_run(program: &Path, error: &LaunchError) -> Failure {
    let error = match error {
        LaunchError::Start(error) => error,
        LaunchError::Talk(error) => return Failure::with_details(FailureKind::Unknown, error.to_string()),
    };
    let kind = match error.kind() {
        io::ErrorKind::NotFound => FailureKind::GitMissing,
        io::ErrorKind::PermissionDenied => FailureKind::AccessDenied(program.to_path_buf()),
        _ => FailureKind::Unknown,
    };
    Failure::with_details(kind, format!("{}: {error}", program.display()))
}

/// Lets a file that a test has just written run. A process that another thread starts meanwhile holds all files open that are being written here, until it is its own program, and
/// what is open for writing can't be started ("Text file busy"). So the file that runs is a copy that this process never had open.
#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used, reason = "a failing step of a test is a failing test")]
pub(crate) fn can_run(file: &std::path::Path) {
    let script = "cp \"$0\" \"$0.new\" && chmod 755 \"$0.new\" && mv \"$0.new\" \"$0\"";
    assert!(std::process::Command::new("sh").args(["-c", script]).arg(file).status().unwrap().success());
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The `git` of this computer, without its configuration.
    pub(crate) async fn git(folder: &Path) -> Git {
        let empty = folder.join("empty-config");
        std::fs::write(&empty, "").unwrap();
        Git::find(Install { system_config: Some(empty.clone()), global_config: Some(empty), ..Install::default() }).await.unwrap()
    }

    #[test]
    fn versions_of_every_system() {
        let read = |text: &str| Version::parse(text.as_bytes()).map(|version| version.to_string());
        assert_eq!(read("git version 2.39.5 (Apple Git-154)\n").as_deref(), Some("2.39.5"));
        assert_eq!(read("git version 2.47.1.windows.1\n").as_deref(), Some("2.47.1"));
        assert_eq!(read("git version 2.50.0-rc1\n").as_deref(), Some("2.50.0"));
        assert_eq!(read("git version 2.50\n").as_deref(), Some("2.50.0"));
        for text in ["", "git version", "git version x.y", "BusyBox v1.36", "git version 99999999999.1"] {
            assert_eq!(read(text), None, "{text}");
        }
        assert!(Version { major: 2, minor: 38, patch: 9 } < OLDEST);
        assert!(Version { major: 3, minor: 0, patch: 0 } > OLDEST);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn the_ssh_that_git_starts_is_asked() {
        if env::var_os("GIT_SSH_COMMAND").is_some() {
            return;
        }
        let folder = tempfile::tempdir().unwrap();
        let config = folder.path().join("config");
        let install = Install { system_config: Some(config.clone()), global_config: Some(config.clone()), ..Install::default() };
        for (own, wanted) in [("echo Own 9.9 >&2; :", Some("Own 9.9")), ("false", None), ("/nowhere/ssh", None)] {
            std::fs::write(&config, format!("[core]\n\tsshCommand = \"{own}\"\n")).unwrap();
            let git = Git::find(install.clone()).await.unwrap();
            assert_eq!(git.ssh_version().await.as_deref(), wanted, "{own}");
        }
    }

    #[test]
    fn only_whole_folders_of_path_are_searched() {
        assert_eq!(in_path("".as_ref()), None);
        assert_eq!(in_path(".".as_ref()), None);
        let empty = tempfile::tempdir().unwrap();
        assert_eq!(in_path(empty.path().as_os_str()), None);
    }

    /// What is tried here is a folder of a stranger that stands in the `PATH` as `.` or as nothing.
    #[cfg(unix)]
    #[tokio::test]
    async fn what_git_starts_is_never_looked_for_in_the_repository() {
        let folder = tempfile::tempdir().unwrap();
        let empty = folder.path().join("empty-config");
        std::fs::write(&empty, "").unwrap();
        let own = env::var("PATH").unwrap();
        let of_the_user = vec![("PATH".to_owned(), Some(format!(".:{own}:bin:").into()))];
        let install = Install { system_config: Some(empty.clone()), global_config: Some(empty), of_the_user, ..Install::default() };
        let git = Git::find(install).await.unwrap();
        let look = git.command("look").setting("alias.look=!/usr/bin/printenv PATH").at(folder.path(), None);
        let said = look.done().await.unwrap().stdout;
        let said = String::from_utf8(said).unwrap();
        assert!(said.trim_end_matches('\n').split(':').all(|folder| folder.starts_with('/')), "{said}");
    }

    #[cfg(unix)]
    #[test]
    fn a_file_that_is_no_program_is_passed_over() {
        let (first, second) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        std::fs::write(first.path().join("git"), "").unwrap();
        let program = second.path().join("git");
        std::fs::write(&program, "").unwrap();
        super::can_run(&program);
        let folders = env::join_paths([first.path(), second.path()]).unwrap();
        assert_eq!(in_path(&folders), Some(program));
    }

    #[tokio::test]
    async fn the_one_of_this_computer_is_found() {
        let folder = tempfile::tempdir().unwrap();
        let git = git(folder.path()).await;
        assert!(git.version() >= OLDEST);
        assert!(git.program().is_absolute());
    }

    #[tokio::test]
    async fn a_named_one_that_is_not_there_is_told() {
        let folder = tempfile::tempdir().unwrap();
        let install = Install { program: Some(folder.path().join("git")), ..Install::default() };
        assert_eq!(Git::find(install).await.unwrap_err().kind, FailureKind::GitMissing);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_old_one_and_something_else_are_told() {
        let folder = tempfile::tempdir().unwrap();
        for (says, wanted) in [("git version 2.25.1", FailureKind::GitTooOld("2.25.1".into())), ("hello", FailureKind::Unknown)] {
            let program = folder.path().join(format!("git-{}", says.len()));
            std::fs::write(&program, format!("#!/bin/sh\necho '{says}'\n")).unwrap();
            super::can_run(&program);
            let install = Install { program: Some(program), ..Install::default() };
            assert_eq!(Git::find(install).await.unwrap_err().kind, wanted);
        }
    }
}
