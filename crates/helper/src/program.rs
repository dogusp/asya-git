//! The small program. It carries a question to the app and the answer back, and knows nothing else.
//!
//! | Started as | With | Prints |
//! | --- | --- | --- |
//! | `credential.helper` | `get`, `store`, `erase`; the remote on its input | name and token, or nothing |
//! | `credential.helper` | `capability` | that there are none |
//! | by hand | `--version` | its name and version |
//! | `GIT_ASKPASS`, `SSH_ASKPASS` | the question | the answer; the exit code says whether there is one |
//!
//! Without the app, with a key that counts no longer, or when it takes too long, it prints nothing and ends, and `git` or `ssh` goes on as if nobody
//! had answered. Secrets are only in buffers that are wiped, never in the standard library's own, and are written to the output alone.

use std::{
    env,
    ffi::{OsStr, OsString},
    fs::File,
    io::{self, Read as _, Write as _},
    process::{Command, ExitCode},
    sync::mpsc,
    thread,
    time::Duration,
};

use secrecy::{ExposeSecret as _, SecretString, zeroize::Zeroizing};

use crate::{
    ADDRESS, KEY, OWN_ASKPASS, credential,
    wire::{self, Action, Bytes, Call, LONGEST, Prompt, Reply, Request},
};

#[cfg(unix)]
#[path = "program/unix.rs"]
mod here;
#[cfg(windows)]
#[path = "program/windows.rs"]
mod here;

/// How long the app may take to say that it heard the question. If it takes longer, it is stuck.
const HEARD: Duration = Duration::from_secs(10);
/// How long somebody may think about the answer. Servers end a connection long before.
const ANSWERED: Duration = Duration::from_mins(15);
/// How often it is looked whether the user's own askpass program has ended.
const LOOK: Duration = Duration::from_millis(50);

/// Runs it with the arguments and variables of this process.
#[must_use]
pub fn main() -> ExitCode {
    let mut arguments = env::args_os().skip(1);
    let (Some(argument), None) = (arguments.next(), arguments.next()) else {
        eprintln!("asya-for-git-helper is started by git and ssh when Asya for Git runs them.");
        return ExitCode::from(2);
    };
    // With the app's variables it is a question that a server wrote.
    if argument == "--version" && env::var_os(ADDRESS).is_none() && env::var_os(KEY).is_none() {
        return match print(concat!("Asya for Git helper ", env!("CARGO_PKG_VERSION"), "\n").as_bytes()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(_) => ExitCode::FAILURE,
        };
    }
    run(&argument).unwrap_or_else(|error| {
        eprintln!("asya-for-git-helper: {error}");
        ExitCode::FAILURE
    })
}

fn run(argument: &OsStr) -> io::Result<ExitCode> {
    if argument == "capability" {
        print(b"version 0\n")?;
        return Ok(ExitCode::SUCCESS);
    }
    let variable = |name| env::var_os(name).filter(|value| !value.is_empty());
    let (Some(address), Some(key)) = (variable(ADDRESS), variable(KEY).and_then(|key| key.into_string().ok())) else {
        return Err(io::Error::other("Asya for Git did not start this"));
    };
    let key = SecretString::from(key);
    if let Some(action) = argument.to_str().and_then(Action::parse) {
        // Without a protocol or a host it is nothing that we know.
        let Some(asked) = credential::read(&input()?) else { return Ok(ExitCode::SUCCESS) };
        if let (Reply::SignIn { user, token }, _) = ask(address, &Call { key, request: Request::Credential(action, asked) })? {
            print(&credential::write(&user, &token))?;
        }
        return Ok(ExitCode::SUCCESS);
    }
    let hint = env::var("SSH_ASKPASS_PROMPT").ok();
    let prompt = Prompt { text: here::bytes(argument), hint, asker: here::asker() };
    let (reply, app) = ask(address, &Call { key, request: Request::Prompt(prompt) })?;
    match reply {
        Reply::Text(text) => print(&line(&text))?,
        Reply::Yes => print(b"yes\n")?,
        Reply::Own => return own(argument, app),
        // Whoever asked says so itself.
        Reply::No | Reply::Taken | Reply::SignIn { .. } => return Ok(ExitCode::FAILURE),
    }
    Ok(ExitCode::SUCCESS)
}

/// What stands on the input, up to the longest message.
fn input() -> io::Result<Bytes> {
    // With room for the whole, so that it is never moved, and for the byte with which the end is found.
    let mut input = Zeroizing::new(Vec::with_capacity(LONGEST + 64));
    let limit = u64::try_from(LONGEST).map_err(io::Error::other)?;
    here::input()?.take(limit).read_to_end(&mut input)?;
    Ok(input)
}

fn print(bytes: &[u8]) -> io::Result<()> {
    let mut output: File = here::output()?;
    output.write_all(bytes)
}

fn line(text: &SecretString) -> Bytes {
    let text = text.expose_secret();
    let mut out = Zeroizing::new(Vec::with_capacity(text.len() + 1));
    out.extend_from_slice(text.as_bytes());
    out.push(b'\n');
    out
}

enum Step {
    Heard,
    Answered(Reply, here::Connection),
}

/// Asks the app. The talking is done on a thread of its own, as a pipe of Windows has no limit of time; when this returns the program ends, and
/// the thread with it. The connection comes back too: it lasts as long as the run.
fn ask(address: OsString, call: &Call) -> io::Result<(Reply, here::Connection)> {
    let message = call.write().ok_or_else(|| io::Error::other("the question is too long"))?;
    let (sender, steps) = mpsc::channel();
    thread::spawn(move || {
        let told = talk(&address, &message, &sender).map(|(reply, app)| Step::Answered(reply, app));
        // Nobody listens any more if it took too long.
        let _ = sender.send(told);
    });
    let step = |limit| steps.recv_timeout(limit).map_err(|_| io::Error::other("Asya for Git does not answer"))?;
    match step(HEARD)? {
        Step::Answered(reply, app) => Ok((reply, app)),
        Step::Heard => match step(ANSWERED)? {
            Step::Answered(reply, app) => Ok((reply, app)),
            Step::Heard => Err(io::ErrorKind::InvalidData.into()),
        },
    }
}

fn talk(address: &OsStr, message: &[u8], steps: &mpsc::Sender<io::Result<Step>>) -> io::Result<(Reply, here::Connection)> {
    let mut app = here::connect(address)?;
    app.write_all(message)?;
    let mut said = reply(&mut app)?;
    if matches!(said, Reply::Taken) {
        let _ = steps.send(Ok(Step::Heard));
        said = reply(&mut app)?;
    }
    Ok((said, app))
}

fn reply(app: &mut here::Connection) -> io::Result<Reply> {
    Reply::read(&wire::receive(app)?).ok_or_else(|| io::ErrorKind::InvalidData.into())
}

/// Lets the user's own askpass program answer, as it would without us, until the run ends: then the app closes the connection.
fn own(question: &OsStr, mut app: here::Connection) -> io::Result<ExitCode> {
    let Some(program) = env::var_os(OWN_ASKPASS).filter(|program| !program.is_empty()) else { return Ok(ExitCode::FAILURE) };
    let mut asking = Command::new(program).arg(question).env_remove(ADDRESS).env_remove(KEY).env_remove(OWN_ASKPASS).spawn()?;
    let (over, is_over) = mpsc::channel::<()>();
    thread::spawn(move || {
        // The app says nothing more. Whatever this brings is the end, and so is the end of `over`.
        let _ = app.read(&mut [0]);
        drop(over);
    });
    loop {
        if let Some(status) = asking.try_wait()? {
            return Ok(if status.success() { ExitCode::SUCCESS } else { ExitCode::FAILURE });
        }
        if is_over.recv_timeout(LOOK) != Err(mpsc::RecvTimeoutError::Timeout) {
            // It fails only if the program has just ended by itself.
            let _ = asking.kill();
            asking.wait()?;
            return Ok(ExitCode::FAILURE);
        }
    }
}
