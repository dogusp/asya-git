//! Inside a Flatpak git runs at the host: only there are the user's own git, hooks, signing, `ssh` and its agent.
//!
//! `flatpak-spawn` starts it there and hands on signals and the exit code. That is not enough to know when git has ended: if `flatpak-spawn` is killed or
//! the session's bus goes away, git goes on at the host, and `flatpak-spawn` can even end with 0. So a small script stands around git. It holds a pipe of
//! its own, which git does not get, and writes the exit code into it. As long as the pipe is open git is running, whatever became of `flatpak-spawn`, and no
//! run is over before it is closed.
//!
//! `--forward-fd`, `--env-fd`, `--watch-bus` and `--unset-env` are in every `flatpak-spawn` since 1.0.5 of flatpak-xdg-utils, which the runtime brings.

use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    fs, io,
    os::{fd::OwnedFd, unix::ffi::OsStrExt as _},
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use command_fds::{CommandFdExt as _, FdMapping};
use process_wrap::tokio::ChildWrapper;
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::unix::pipe,
    process::Command,
    time::timeout,
};
use tokio_util::sync::CancellationToken;

use super::{
    Look,
    process::{self, Launch, LaunchError},
};
use crate::bytes::{self, Malformed};

/// It comes with the runtime of every Flatpak.
const SPAWN: &str = "/usr/bin/flatpak-spawn";
/// Every Flatpak has it, and nothing else does.
const INFO: &str = "/.flatpak-info";
/// Where the files of the app are for the app itself.
const APP: &str = "/app";
/// Where `flatpak-spawn` reads the variables. In its arguments every user of the computer could read them, and one is the key of the helper.
const VARIABLES: i32 = 8;
/// Where the script says what became of git. A shell knows only one digit.
const TOLD: i32 = 9;
/// `flatpak-spawn` hands it to the whole group at the host, hooks included; `SIGTERM` would reach the script alone.
const SIGINT: i32 = 2;
/// How long the host may take to end git hard.
const PATIENCE: Duration = Duration::from_secs(5);
/// How long what was told already takes to be read.
const GLANCE: Duration = Duration::from_millis(100);

/// What stands around git: first how many variables follow, then these, then git. It tells its own number, which is that of the group, and then the exit code,
/// or `none` if there is no such program.
///
/// A shell runs a trap only when the program it waits for has ended, so git tidies up first. What git started and did not hear the wish is ended then, by a
/// signal to the own group: from outside the number could be another's by now.
const AROUND: &str = r#"echo "$$" >&9
asya_asked=
trap 'asya_asked=1' INT
asya_left=$1
shift
while [ "$asya_left" -gt 0 ]; do
    export "$1"
    shift
    asya_left=$((asya_left - 1))
done
command -v "$1" >/dev/null 2>&1 || { echo none >&9; exit 127; }
[ -z "$asya_asked" ] || exit 130
"$@" 9>&-
asya_code=$?
echo "$asya_code" >&9
[ -z "$asya_asked" ] || kill -s KILL 0
exit "$asya_code"
"#;

/// Ends a whole group.
const END_GROUP: &str = r#"kill -s KILL -- "-$1""#;

/// The variables of the user's session that the engine itself has to know. Those of the sandbox are others.
const SESSION: [&str; 4] = ["GIT_ASKPASS", "SSH_ASKPASS", "LC_ALL", "GIT_CONFIG_COUNT"];

/// Where git is, then each of [`SESSION`]: nothing if it is not set, else `=` and its value.
const LOOK: &str = r#"printf '%s\0' "$(command -v git)" "${GIT_ASKPASS+=$GIT_ASKPASS}" "${SSH_ASKPASS+=$SSH_ASKPASS}" "${LC_ALL+=$LC_ALL}" "${GIT_CONFIG_COUNT+=$GIT_CONFIG_COUNT}""#;

/// The computer outside of the sandbox.
#[derive(Debug, Clone)]
pub(crate) struct Host {
    spawn: PathBuf,
    info: PathBuf,
}

impl Host {
    /// None if we are in no Flatpak.
    pub(crate) fn of_this_sandbox() -> Option<Self> {
        Path::new(INFO).is_file().then(|| Self { spawn: SPAWN.into(), info: INFO.into() })
    }

    /// Looks for git in the `PATH` of the user's session, and what else of that session matters.
    pub(crate) async fn look(&self) -> Result<Look, LaunchError> {
        let said = process::launch(Launch {
            program: "/bin/sh".into(),
            arguments: vec!["-c".into(), LOOK.into()],
            environment: Vec::new(),
            folder: None,
            input: Vec::new(),
            limit: 1 << 20,
            progress: None,
            cancel: CancellationToken::new(),
            host: Some(self.clone()),
        })
        .await?;
        parse_look(&said.stdout).map_err(|error| LaunchError::Talk(io::Error::other(error)))
    }

    /// What the host calls a file of the app. It is read anew each time; a file that is not the app's has the same name on both sides.
    pub(crate) fn name_of(&self, file: &Path) -> PathBuf {
        let Ok(inside) = file.strip_prefix(APP) else { return file.to_path_buf() };
        match fs::read(&self.info).ok().as_deref().and_then(app_path) {
            Some(app) => app.join(inside),
            None => file.to_path_buf(),
        }
    }

    /// The command that starts a program at the host, and the way to hear of its end. The caller sees to input and output.
    pub(crate) fn command(&self, launch: &Launch) -> io::Result<(Command, Far)> {
        let Variables { handed, named, taken_out } = Variables::of(&launch.environment)?;
        let (variables, ours) = io::pipe()?;
        let (told, tell) = io::pipe()?;
        let told = pipe::Receiver::from_owned_fd(OwnedFd::from(told))?;
        let mut ours = pipe::Sender::from_owned_fd(OwnedFd::from(ours))?;

        let mut command = Command::new(&self.spawn);
        command.args(["--host", "--watch-bus"]).arg(format!("--env-fd={VARIABLES}")).arg(format!("--forward-fd={TOLD}"));
        for name in taken_out {
            command.arg(glued("--unset-env=", &name));
        }
        // The folder of the app is none at the host.
        command.arg(glued("--directory=", launch.folder.as_deref().unwrap_or(Path::new("/")).as_os_str()));
        command.args(["/bin/sh", "-c", AROUND, "sh"]).arg(named.len().to_string()).args(named);
        command.arg(&launch.program).args(&launch.arguments);
        command
            .fd_mappings(vec![
                FdMapping { parent_fd: variables.into(), child_fd: VARIABLES },
                FdMapping { parent_fd: tell.into(), child_fd: TOLD },
            ])
            .map_err(io::Error::other)?;
        // More than a pipe holds would block. If nobody reads, the pipe breaks, and the run says itself why.
        tokio::spawn(async move {
            let _ = ours.write_all(&handed).await;
        });
        Ok((command, Far { spawn: self.spawn.clone(), told, heard: Vec::new(), closed: false }))
    }
}

/// A run at the host.
pub(crate) struct Far {
    spawn: PathBuf,
    told: pipe::Receiver,
    heard: Vec<u8>,
    closed: bool,
}

impl Far {
    /// Asks git and all it started to end. Gives whether waiting for that makes sense.
    pub(crate) fn ask_to_end(&self, spawn: &dyn ChildWrapper) -> bool {
        !self.closed && spawn.signal(SIGINT).is_ok()
    }

    /// Waits until git has ended at the host. If this future is dropped, nothing that was told is lost.
    pub(crate) async fn ended(&mut self) -> io::Result<()> {
        let mut bytes = [0; 64];
        while !self.closed {
            match self.told.read(&mut bytes).await? {
                0 => self.closed = true,
                read => self.heard.extend_from_slice(&bytes[..read]),
            }
        }
        Ok(())
    }

    /// Ends the whole group at the host. To kill `flatpak-spawn` would only ask it once more. Gives whether the host did it; the end itself is to be awaited.
    pub(crate) async fn end_hard(&mut self) -> bool {
        if timeout(GLANCE, self.ended()).await.is_ok() {
            return true;
        }
        // The pipe is open, so the script is still there and the number is its own.
        let Some(group) = self.line(0).and_then(|line| line.parse::<u32>().ok()).filter(|group| *group > 1) else { return false };
        let mut command = Command::new(&self.spawn);
        command.args(["--host", "--directory=/", "/bin/sh", "-c", END_GROUP, "sh"]).arg(group.to_string());
        command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true);
        matches!(timeout(PATIENCE, command.status()).await, Ok(Ok(status)) if status.success())
    }

    /// The exit code after the end; none if a signal ended it.
    ///
    /// # Errors
    /// If it never began: `NotFound` if there is no such program, else with what `flatpak-spawn` said.
    pub(crate) fn code(&self, said: &[u8]) -> io::Result<Option<i32>> {
        if self.line(0).is_none() {
            return Err(io::Error::other(String::from_utf8_lossy(said).trim().to_owned()));
        }
        match self.line(1) {
            Some("none") => Err(io::ErrorKind::NotFound.into()),
            code => Ok(code.and_then(|code| code.parse().ok())),
        }
    }

    fn line(&self, number: usize) -> Option<&str> {
        std::str::from_utf8(&self.heard).ok()?.lines().nth(number)
    }
}

/// The variables of a run, sorted by the way they take.
#[derive(Debug, Default, PartialEq, Eq)]
struct Variables {
    /// `NAME=value` and a zero byte each.
    handed: Vec<u8>,
    /// The bus carries only Unicode, so a path that is none has to stand in the arguments. Nothing secret is among them: a key is ASCII.
    named: Vec<OsString>,
    taken_out: Vec<OsString>,
}

impl Variables {
    fn of(environment: &[(OsString, Option<OsString>)]) -> io::Result<Self> {
        // The later one of two counts.
        let last: BTreeMap<&OsStr, Option<&OsStr>> = environment.iter().map(|(name, value)| (name.as_os_str(), value.as_deref())).collect();
        let mut variables = Self::default();
        for (name, value) in last {
            let Some(value) = value else {
                variables.taken_out.push(name.to_owned());
                continue;
            };
            let mut line = name.to_owned();
            line.push("=");
            line.push(value);
            if line.as_bytes().contains(&0) {
                return Err(io::Error::new(io::ErrorKind::InvalidInput, "a zero byte in a variable"));
            }
            if line.to_str().is_some() {
                variables.handed.extend_from_slice(line.as_bytes());
                variables.handed.push(0);
            } else {
                variables.named.push(line);
            }
        }
        Ok(variables)
    }
}

fn glued(option: &str, value: &OsStr) -> OsString {
    let mut glued = OsString::from(option);
    glued.push(value);
    glued
}

fn parse_look(answer: &[u8]) -> Result<Look, Malformed> {
    let wrong = || Malformed("what the host says of itself");
    let mut parts = answer.strip_suffix(&[0]).ok_or_else(wrong)?.split(|byte| *byte == 0);
    let git = bytes::path(parts.next().ok_or_else(wrong)?);
    let mut session = Vec::new();
    for name in SESSION {
        let part = parts.next().ok_or_else(wrong)?;
        if let Some(value) = part.strip_prefix(b"=") {
            session.push((name, OsStr::from_bytes(value).to_owned()));
        } else if !part.is_empty() {
            return Err(wrong());
        }
    }
    if parts.next().is_some() {
        return Err(wrong());
    }
    // A folder of `PATH` that is not absolute would mean another git wherever we stand.
    Ok(Look { git: git.filter(|git| git.is_absolute()), session })
}

/// `app-path` of the group `Instance`, in the form of a key file of `GLib`.
fn app_path(info: &[u8]) -> Option<PathBuf> {
    let mut inside = false;
    for line in info.split(|byte| *byte == b'\n') {
        if line.starts_with(b"[") {
            inside = line.trim_ascii_end() == b"[Instance]";
        } else if inside && let Some(value) = line.strip_prefix(b"app-path").and_then(|rest| rest.trim_ascii_start().strip_prefix(b"=")) {
            return Some(PathBuf::from(OsStr::from_bytes(&plain(value.trim_ascii())?))).filter(|path| path.is_absolute());
        }
    }
    None
}

/// Takes the escapes out of a value of a key file.
fn plain(value: &[u8]) -> Option<Vec<u8>> {
    let mut plain = Vec::with_capacity(value.len());
    let mut rest = value.iter();
    while let Some(&byte) = rest.next() {
        plain.push(if byte == b'\\' {
            match rest.next()? {
                b's' => b' ',
                b'n' => b'\n',
                b't' => b'\t',
                b'r' => b'\r',
                b'\\' => b'\\',
                _ => return None,
            }
        } else {
            byte
        });
    }
    Some(plain)
}

#[cfg(test)]
mod tests;
