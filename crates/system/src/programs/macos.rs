//! Programs on a Mac: `/usr/bin/open`, the system's own, starts an `.app` with a file; anything else is started itself.

use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
    process::Command,
};

use objc2_app_kit::NSWorkspace;
use objc2_foundation::NSString;

use crate::login;

use super::{Start, StartError, as_the_user_has_it, changed, detach};

/// The variable with the user's own folder.
pub(super) const HOME: &str = "HOME";

pub(super) fn check(program: &Path) -> Result<(), StartError> {
    if program.exists() { Ok(()) } else { Err(StartError::NoProgram(program.display().to_string())) }
}

pub(super) async fn run(start: Start) -> Result<(), StartError> {
    let path = login::path().await;
    detach(&mut command(&start, path.as_deref())).await
}

/// `path` is where the user's programs are, if it is not the `PATH` of this program: an editor looks there for `git` and for its tools. An app that `open`
/// starts gets its environment from the system, not from here.
fn command(start: &Start, path: Option<&OsStr>) -> Command {
    let is_app = start.program.extension().is_some_and(|ending| ending.eq_ignore_ascii_case("app"));
    let mut command = if is_app {
        let mut open = Command::new("/usr/bin/open");
        // What `open` is given itself are files. Arguments of the app's own only a new start of it can take.
        let are_files = start.arguments.iter().all(|argument| Path::new(argument).is_absolute());
        if are_files {
            open.arg("-a").arg(&start.program);
        } else {
            open.arg("-n").arg("-a").arg(&start.program).arg("--args");
        }
        open
    } else {
        Command::new(&start.program)
    };
    as_the_user_has_it(&mut command, changed());
    if let Some(path) = path {
        command.env("PATH", path);
    }
    command.args(&start.arguments).envs(start.environment.iter().map(|(name, value)| (name, value)));
    if let Some(folder) = &start.folder {
        command.current_dir(folder);
    }
    command
}

/// Where the app with this identifier is.
pub(crate) fn app(identifier: &str) -> Option<PathBuf> {
    let found = NSWorkspace::sharedWorkspace().URLForApplicationWithBundleIdentifier(&NSString::from_str(identifier))?;
    found.to_file_path().filter(|path| path.exists())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(start: &Start) -> Vec<String> {
        let command = command(start, None);
        let words = std::iter::once(command.get_program()).chain(command.get_args());
        words.map(|word| word.to_str().unwrap().to_owned()).collect()
    }

    #[test]
    fn an_app_is_opened_and_a_program_started() {
        let app = Path::new("/Applications/A.app");
        assert_eq!(words(&Start::new(app, ["/a b".into()])), ["/usr/bin/open", "-a", "/Applications/A.app", "/a b"]);
        assert_eq!(
            words(&Start::new(app, ["-x".into(), "/a".into()])),
            ["/usr/bin/open", "-n", "-a", "/Applications/A.app", "--args", "-x", "/a"]
        );
        assert_eq!(words(&Start::new(Path::new("/bin/ls"), ["-x".into()])), ["/bin/ls", "-x"]);
    }

    #[test]
    fn a_program_gets_the_path_of_the_user() {
        let start = Start::new(Path::new("/bin/ls"), []);
        let path_of = |command: &Command| command.get_envs().find(|(name, _)| *name == "PATH").map(|(_, value)| value.map(OsStr::to_owned));
        assert_eq!(path_of(&command(&start, Some("/opt/homebrew/bin".as_ref()))), Some(Some("/opt/homebrew/bin".into())));
        assert_eq!(path_of(&command(&start, None)), None);
    }

    #[test]
    fn apps_are_found_by_their_identifier() {
        assert!(app("com.apple.Terminal").is_some_and(|path| path.ends_with("Terminal.app")));
        assert_eq!(app("io.github.dogusp.not-there"), None);
    }
}
