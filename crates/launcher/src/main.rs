//! The command `asya-for-git` in a terminal of Windows.
//!
//! The app itself belongs to no console, so a terminal shows nothing that it says, and its folder can't stand in the user's `PATH`: Qt's libraries and our own
//! Git lie there, and other programs would find them. So this small program lies alone in `bin` beside them, as `bin\asya-for-git.exe`. It starts
//! the app with the words it was given and ends, and the terminal has its prompt back. It is a program and no `.cmd`, because a `.cmd` reads `&` and
//! `%` in an address as its own.
//!
//! Only the package for Windows has it (packaging/windows/build.sh): on Linux the program itself is the command, and on a Mac a script is
//! (packaging/macos/asya-for-git). It builds and is tested everywhere.

use std::{
    ffi::{OsStr, OsString},
    io::{self, Write as _},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
};

/// Only Windows needs it. It is tested everywhere.
#[cfg(any(windows, test))]
mod quoting;
#[cfg_attr(windows, path = "system/windows.rs")]
#[cfg_attr(unix, path = "system/unix.rs")]
mod system;

const USAGE: &str = "usage: asya-for-git [<folder> | <address>]\n\nWithout anything the window comes to the front. A folder is opened, and an address that \
    begins with https is offered to be cloned.";
/// As the shells have it for a command that was not written right.
const WRONG: u8 = 2;

fn main() -> ExitCode {
    let words: Vec<OsString> = std::env::args_os().skip(1).collect();
    match run(&words) {
        Ok(code) => code,
        Err(problem) => {
            // Without anybody to read it there is nobody to tell.
            let _ = writeln!(io::stderr(), "asya-for-git: {problem}");
            ExitCode::FAILURE
        }
    }
}

fn run(words: &[OsString]) -> Result<ExitCode, String> {
    let app = app()?;
    match words {
        [word] if word == "--version" => return answer(&app, words),
        [] => {}
        [word] if !word.is_empty() && !word.as_encoded_bytes().starts_with(b"-") => is_there(word)?,
        _ => {
            let _ = writeln!(io::stderr(), "{USAGE}");
            return Ok(ExitCode::from(WRONG));
        }
    }
    // Its end is not waited for.
    system::start_apart(&app, words).map_err(|error| could_not(&app, &error))?;
    Ok(ExitCode::SUCCESS)
}

/// It lies one folder above this program, under the same name.
fn app() -> Result<PathBuf, String> {
    let own = std::env::current_exe().map_err(|error| format!("its own place is not known: {error}"))?;
    let app = own.parent().and_then(Path::parent).map(|folder| folder.join("asya-for-git").with_extension(std::env::consts::EXE_EXTENSION));
    app.filter(|app| app.is_file()).ok_or_else(|| "Asya for Git is not where it was installed. Install it again.".to_owned())
}

/// The window would say it too, but who typed it looks here. What an address leads to is the app's matter.
fn is_there(word: &OsStr) -> Result<(), String> {
    if word.to_string_lossy().contains("://") || Path::new(word).exists() {
        return Ok(());
    }
    Err(format!("there is no such folder: {}", word.display()))
}

/// Here the answer is waited for and handed on: the app has no console to write to.
fn answer(app: &Path, words: &[OsString]) -> Result<ExitCode, String> {
    let output = Command::new(app).args(words).stdin(Stdio::null()).output().map_err(|error| could_not(app, &error))?;
    // Whoever closed the output wants no answer.
    let _ = io::stdout().write_all(&output.stdout);
    let _ = io::stderr().write_all(&output.stderr);
    Ok(if output.status.success() { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}

fn could_not(app: &Path, error: &io::Error) -> String {
    format!("{} could not be started: {error}", app.display())
}
