//! Starting programs of the user's: apart from us, so that they outlive us, with a list of arguments and never through a shell.

use std::{
    ffi::{OsStr, OsString},
    io,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::OnceLock,
    time::Duration,
};

use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;

#[cfg(target_os = "linux")]
#[path = "programs/linux.rs"]
pub(crate) mod here;
#[cfg(target_os = "macos")]
#[path = "programs/macos.rs"]
pub(crate) mod here;
#[cfg(windows)]
#[path = "programs/windows.rs"]
pub(crate) mod here;

/// What stands for the file or folder in the arguments of a command of the user's own.
pub const PLACEHOLDER: &str = "%TARGET_PATH%";

/// A program that ends this fast with an error did not start for the user.
const SETTLING: Duration = Duration::from_millis(700);

/// What this program changed in its own environment: each variable as the user has it, or none if they don't have it.
pub(crate) type Changed = [(OsString, Option<OsString>)];

static CHANGED: OnceLock<Vec<(OsString, Option<OsString>)>> = OnceLock::new();

/// Tells what this program changed in its own environment, so that every program it starts gets the user's: a value, or none for a variable they don't
/// have. Once, before the first is started; what comes later is passed over.
pub fn use_environment_of_the_user<N: Into<OsString>>(changed: impl IntoIterator<Item = (N, Option<OsString>)>) {
    if CHANGED.set(changed.into_iter().map(|(name, value)| (name.into(), value)).collect()).is_err() {
        tracing::debug!("the environment of the user is known already");
    }
}

pub(crate) fn changed() -> &'static Changed {
    CHANGED.get().map_or(&[], Vec::as_slice)
}

/// Gives `command` the user's environment in place of ours. What it needs of its own is set after this.
pub(crate) fn as_the_user_has_it(command: &mut Command, changed: &Changed) {
    for (name, value) in changed {
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
    }
}

/// Why a program was not started.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StartError {
    /// The program is not there any more.
    #[error("the program is not there: {0}")]
    NoProgram(String),
    /// What was to be opened is not there.
    #[error("this is not there any more: {0}")]
    NoTarget(String),
    /// A terminal begins in a folder, and this is none.
    #[error("this is not a folder: {0}")]
    NotAFolder(String),
    /// The program or the target is not named by its whole path.
    #[error("the whole path is needed: {0}")]
    NotWhole(String),
    /// On Windows only a program itself is started; a `.cmd` or `.bat` would go through a shell.
    #[error("choose the program itself, a file that ends in .exe: {0}")]
    NotAProgram(String),
    /// The arguments say nowhere what to open.
    #[error("the arguments need {PLACEHOLDER} where the path belongs")]
    NoPlaceholder,
    /// A quotation mark in the arguments has no second one.
    #[error("a quotation mark in the arguments is not closed")]
    OpenQuote,
    /// It ended at once, with this code if there is one.
    #[error("the program ended at once with an error")]
    Ended(Option<i32>),
    /// Anything else, in the system's words.
    #[error("the program could not be started: {0}")]
    Other(String),
}

/// A program of the user's own choice, as an editor or a terminal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Custom {
    /// Its whole path; on a Mac also an `.app`.
    pub program: PathBuf,
    /// Its arguments as typed: parted by spaces, with quotation marks around what has some, and [`PLACEHOLDER`] for the path.
    pub arguments: String,
}

impl Custom {
    /// Whether it could be started, for the settings to say while it is typed. **This looks at the disk.**
    ///
    /// # Errors
    ///
    /// What is wrong with it.
    pub fn check(&self) -> Result<(), StartError> {
        let arguments = split(&self.arguments)?;
        if !arguments.iter().any(|argument| argument.contains(PLACEHOLDER)) {
            return Err(StartError::NoPlaceholder);
        }
        if !self.program.is_absolute() {
            return Err(StartError::NotWhole(self.program.display().to_string()));
        }
        here::check(&self.program)
    }

    /// Opens `target`, a whole path, with it. It learns the path from its arguments alone, also as a terminal: it begins in the user's own folder,
    /// as an editor does, because Windows would run programs that lie in a repository.
    ///
    /// # Errors
    ///
    /// [`StartError`].
    pub async fn open(&self, target: &Path) -> Result<(), StartError> {
        let own = self.clone();
        blocking(move || own.check()).await?;
        is_folder(target).await?;
        let arguments = split(&self.arguments)?;
        Start::new(&self.program, arguments.iter().map(|argument| fill(argument, target))).run().await
    }
}

/// A program and how it is started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Start {
    pub(crate) program: PathBuf,
    pub(crate) arguments: Vec<OsString>,
    /// The folder it begins in, for a terminal. Without one it begins in the user's own: Windows looks for the programs and libraries that a
    /// program asks for by name in the folder it began in, too, and strangers write what is in a repository.
    pub(crate) folder: Option<PathBuf>,
    pub(crate) environment: Vec<(&'static str, String)>,
    /// Windows: it lives in a console, which has to be made for it.
    pub(crate) needs_console: bool,
}

impl Start {
    pub(crate) fn new(program: &Path, arguments: impl IntoIterator<Item = OsString>) -> Self {
        Self {
            program: program.to_owned(),
            arguments: arguments.into_iter().collect(),
            folder: None,
            environment: Vec::new(),
            needs_console: false,
        }
    }

    pub(crate) async fn run(mut self) -> Result<(), StartError> {
        let ready = blocking(move || {
            here::check(&self.program)?;
            if self.folder.is_none() {
                self.folder = own_folder(std::env::var_os(here::HOME), &self.program);
            }
            Ok(self)
        });
        here::run(ready.await?).await
    }
}

/// The user's own folder, or, should there be none, the program's: never the one we are in, which may be a repository.
fn own_folder(home: Option<OsString>, program: &Path) -> Option<PathBuf> {
    let home = home.map(PathBuf::from).filter(|home| home.is_absolute() && home.is_dir());
    home.or_else(|| program.parent().map(Path::to_owned))
}

/// Whether `target` is a folder, if it can be handed to a program at all. A path that is not whole could be taken for an option, or for another
/// file.
pub(crate) async fn is_folder(target: &Path) -> Result<bool, StartError> {
    if !target.is_absolute() {
        return Err(StartError::NotWhole(target.display().to_string()));
    }
    let own = target.to_owned();
    blocking(move || match std::fs::metadata(&own) {
        Ok(found) => Ok(found.is_dir()),
        Err(_) => Err(StartError::NoTarget(own.display().to_string())),
    })
    .await
}

/// Runs `work`, which waits for the disk, on a thread that may wait.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T, StartError> + Send + 'static) -> Result<T, StartError> {
    tokio::task::spawn_blocking(work).await.map_err(|error| StartError::Other(error.to_string()))?
}

/// Starts `command` with nothing of ours: no input or output, and on Unix out of our group, so that no signal to us reaches it.
pub(crate) async fn detach(command: &mut Command) -> Result<(), StartError> {
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(command, 0);
    let child = command.spawn().map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => StartError::NoProgram(command.get_program().display().to_string()),
        _ => StartError::Other(error.to_string()),
    })?;
    settle(child).await
}

/// Waits a moment for an early end. The wait goes on in a thread, as an ended program stays in the system's list until somebody asks.
async fn settle(mut child: Child) -> Result<(), StartError> {
    let (ended, end) = oneshot::channel();
    std::thread::Builder::new()
        .name("child".to_owned())
        .spawn(move || {
            // Nobody listens after the moment is over.
            let _ = ended.send(child.wait());
        })
        .map_err(|error| StartError::Other(error.to_string()))?;
    match tokio::time::timeout(SETTLING, end).await {
        Ok(Ok(Ok(status))) if !status.success() => Err(StartError::Ended(status.code())),
        _ => Ok(()),
    }
}

/// Parts `text` into arguments: by spaces outside of `"…"` and `'…'`. `\"` is a quotation mark; any other `\` is itself, as Windows' paths need.
fn split(text: &str) -> Result<Vec<String>, StartError> {
    let mut arguments = Vec::new();
    let mut argument: Option<String> = None;
    let mut quote = None;
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        match (quote, letter) {
            (_, '\\') if letters.peek() == Some(&'"') => {
                letters.next();
                argument.get_or_insert_default().push('"');
            }
            (Some(open), _) if open == letter => quote = None,
            (None, '"' | '\'') => {
                quote = Some(letter);
                // `""` is an argument, too.
                argument.get_or_insert_default();
            }
            (None, _) if letter.is_whitespace() => arguments.extend(argument.take()),
            _ => argument.get_or_insert_default().push(letter),
        }
    }
    if quote.is_some() {
        return Err(StartError::OpenQuote);
    }
    arguments.extend(argument);
    Ok(arguments)
}

/// `argument` with the path in its place.
pub(crate) fn fill(argument: &str, target: &Path) -> OsString {
    let mut filled = OsString::new();
    for (number, piece) in argument.split(PLACEHOLDER).enumerate() {
        if number > 0 {
            filled.push(target);
        }
        filled.push(OsStr::new(piece));
    }
    filled
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn arguments_are_parted_as_typed() {
        for (text, parts) in [
            ("", vec![]),
            ("  a   b ", vec!["a", "b"]),
            (r#"-n "a b" 'c "d'"#, vec!["-n", "a b", "c \"d"]),
            (r#"--x="a b"c"#, vec!["--x=a bc"]),
            (r#""" ''"#, vec!["", ""]),
            (r#"\"a \"b"#, vec!["\"a", "\"b"]),
            (r"C:\a\b \\s\t", vec![r"C:\a\b", r"\\s\t"]),
            ("$HOME `id` ; rm * && x | y > z", vec!["$HOME", "`id`", ";", "rm", "*", "&&", "x", "|", "y", ">", "z"]),
        ] {
            assert_eq!(split(text).unwrap(), parts, "{text}");
        }
        assert_eq!(split("a \"b"), Err(StartError::OpenQuote));
        assert_eq!(split("it's"), Err(StartError::OpenQuote));
    }

    #[test]
    fn the_path_goes_where_the_placeholder_is_and_stays_one_argument() {
        let target = Path::new("/a b/$(id) \"c\"");
        assert_eq!(fill("%TARGET_PATH%", target), target.as_os_str());
        assert_eq!(fill("--dir=%TARGET_PATH%:%TARGET_PATH%", target), "--dir=/a b/$(id) \"c\":/a b/$(id) \"c\"");
        assert_eq!(fill("-n", target), "-n");
    }

    #[test]
    fn a_command_of_the_users_is_checked() {
        let program = std::env::current_exe().unwrap();
        let custom = |program: &Path, arguments: &str| Custom { program: program.to_owned(), arguments: arguments.to_owned() }.check();
        custom(&program, "\"%TARGET_PATH%\"").unwrap();
        assert_eq!(custom(&program, "-n"), Err(StartError::NoPlaceholder));
        assert!(matches!(custom(Path::new("code"), PLACEHOLDER), Err(StartError::NotWhole(_))));
        let gone = program.with_file_name("not-there.exe");
        assert!(matches!(custom(&gone, PLACEHOLDER), Err(StartError::NoProgram(_))));
    }

    #[tokio::test]
    async fn only_a_whole_path_that_is_there_is_opened() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("a");
        std::fs::write(&file, "").unwrap();
        assert_eq!(is_folder(&file).await, Ok(false));
        assert_eq!(is_folder(folder.path()).await, Ok(true));
        assert!(matches!(is_folder(Path::new("--help")).await, Err(StartError::NotWhole(_))));
        assert!(matches!(is_folder(&folder.path().join("b")).await, Err(StartError::NoTarget(_))));
    }

    #[test]
    fn what_we_changed_is_put_back_for_others() {
        let mut command = Command::new("x");
        as_the_user_has_it(&mut command, &[("QT_PLUGIN_PATH".into(), Some("/theirs".into())), ("OURS".into(), None)]);
        let environment: Vec<_> = command.get_envs().collect();
        assert!(environment.contains(&(OsStr::new("QT_PLUGIN_PATH"), Some(OsStr::new("/theirs")))));
        assert!(environment.contains(&(OsStr::new("OURS"), None)));
    }

    #[test]
    fn a_program_begins_in_the_users_folder_or_its_own() {
        let home = tempfile::tempdir().unwrap();
        let program = home.path().join("programs").join("x");
        let of = |home: &Path| own_folder(Some(home.as_os_str().to_owned()), &program);
        assert_eq!(of(home.path()).as_deref(), Some(home.path()));
        for bad in [Path::new("."), Path::new(""), &home.path().join("gone")] {
            assert_eq!(of(bad).as_deref(), program.parent());
        }
        assert_eq!(own_folder(None, &program).as_deref(), program.parent());
    }

    /// The command writes down where it is.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_command_of_the_users_does_not_begin_in_the_repository() {
        let repository = tempfile::tempdir().unwrap();
        let arguments = r#"-c 'pwd -P > "$1/where"' sh %TARGET_PATH%"#.to_owned();
        Custom { program: "/bin/sh".into(), arguments }.open(repository.path()).await.unwrap();
        let began = std::fs::read_to_string(repository.path().join("where")).unwrap();
        assert!(!began.trim().is_empty());
        assert_ne!(Path::new(began.trim()), repository.path().canonicalize().unwrap());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_early_end_with_an_error_is_told_and_another_is_not() {
        assert_eq!(detach(&mut Command::new("false")).await, Err(StartError::Ended(Some(1))));
        assert_eq!(detach(&mut Command::new("true")).await, Ok(()));
        assert_eq!(detach(Command::new("sleep").arg("2")).await, Ok(()));
        assert!(matches!(detach(&mut Command::new("/not/there")).await, Err(StartError::NoProgram(_))));
    }

    proptest! {
        #[test]
        fn quoted_text_is_always_one_argument(text in "[^\"\\\\]{0,30}") {
            prop_assert_eq!(split(&format!("\"{text}\"")).unwrap(), vec![text]);
        }

        #[test]
        fn nothing_typed_makes_it_panic(text in ".{0,60}") {
            let _ = split(&text);
        }
    }
}
