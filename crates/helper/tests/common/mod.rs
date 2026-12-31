//! What the tests of this folder share.
#![allow(dead_code, reason = "each file uses a part of it")]

use std::{path::Path, process::Stdio};

use asya_for_git_helper::{ADDRESS, Answer, Event, KEY, OWN_ASKPASS, Question, Run, Ssh};
use asya_for_git_model::{AccountId, Host, ServiceKind};
use secrecy::ExposeSecret as _;
use tokio::{
    io::AsyncWriteExt as _,
    process::Command,
    task::JoinHandle,
    time::{Duration, timeout},
};

/// Longer than anything here may take, and shorter than the patience of the program.
pub(crate) const SOON: Duration = Duration::from_secs(30);

/// One that says when a server asks.
pub(crate) const SSH: Ssh = Ssh::Version { major: 9, minor: 2 };

/// The program itself.
pub(crate) fn helper() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_asya-for-git-helper"))
}

pub(crate) fn account(host: &str) -> AccountId {
    AccountId { service: ServiceKind::GitLab, host: Host::parse(host).unwrap(), user: "7".into() }
}

pub(crate) fn sign_in(token: &str) -> Answer {
    Answer::SignIn { user: "mara".into(), token: token.into() }
}

/// The next event, which has to be a question.
pub(crate) async fn question(run: &mut Run) -> Question {
    match timeout(SOON, run.next()).await.unwrap() {
        Some(Event::Asked(question)) => question,
        other => panic!("{other:?}"),
    }
}

/// How a program ended.
#[derive(Debug)]
pub(crate) struct Said {
    pub(crate) code: Option<i32>,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
}

/// Runs a program in the background. It is stopped if the task is.
pub(crate) fn start(mut command: Command, input: &str) -> JoinHandle<Said> {
    let input = input.to_owned();
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    tokio::spawn(async move {
        let mut child = command.spawn().unwrap();
        let mut pipe = child.stdin.take().unwrap();
        // One that doesn't read its input is no error.
        let _ = pipe.write_all(input.as_bytes()).await;
        drop(pipe);
        let output = timeout(SOON, child.wait_with_output()).await.unwrap().unwrap();
        Said {
            code: output.status.code(),
            stdout: String::from_utf8(output.stdout).unwrap(),
            stderr: String::from_utf8(output.stderr).unwrap(),
        }
    })
}

/// The program with one argument, as `git` or `ssh` starts it.
pub(crate) fn program(run: &Run, argument: &str) -> Command {
    let mut command = Command::new(helper());
    command.arg(argument).env(ADDRESS, run.address()).env(KEY, run.key().expose_secret());
    command.env_remove(OWN_ASKPASS).env_remove("SSH_ASKPASS_PROMPT");
    command
}

/// The real `git` in a folder that is its whole world, with `config` as the user's configuration and all that lets it ask.
pub(crate) fn git(folder: &Path, config: &str, run: &Run, arguments: &[&str]) -> Command {
    let file = folder.join("config");
    std::fs::write(&file, config).unwrap();
    let mut command = Command::new("git");
    command.args(arguments).current_dir(folder);
    for name in ["GIT_CONFIG_PARAMETERS", "GIT_DIR", "XDG_CONFIG_HOME", "HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy", OWN_ASKPASS]
    {
        command.env_remove(name);
    }
    command
        .env("HOME", folder)
        .env("GIT_CEILING_DIRECTORIES", folder)
        .env("GIT_CONFIG_GLOBAL", file)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .env("GIT_ASKPASS", helper())
        .env(ADDRESS, run.address())
        .env(KEY, run.key().expose_secret());
    let settings = run.settings(helper()).unwrap();
    command.env("GIT_CONFIG_COUNT", settings.len().to_string());
    for (number, (key, value)) in settings.into_iter().enumerate() {
        command.env(format!("GIT_CONFIG_KEY_{number}"), key).env(format!("GIT_CONFIG_VALUE_{number}"), value);
    }
    command
}
