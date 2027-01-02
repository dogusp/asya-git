//! Asking a shell for its `PATH`, as if the user had opened a terminal.
//!
//! Start files are programs of the user's: they print greetings, ask questions, start something in the background or never end. So the answer stands between two
//! marks on lines of their own, there is nothing to type and no terminal, and only the answer is waited for, and not for long.

use std::{
    ffi::{OsStr, OsString},
    io,
    os::unix::ffi::{OsStrExt as _, OsStringExt as _},
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

#[cfg(target_os = "macos")]
use process_wrap::tokio::ProcessGroup;
#[cfg(not(target_os = "macos"))]
use process_wrap::tokio::ProcessSession;
use process_wrap::tokio::{ChildWrapper, CommandWrap};
use tokio::{
    io::{AsyncRead, AsyncReadExt as _},
    process::Command,
    time::timeout,
};

/// What the shell runs. Whole paths and `;` mean the same to sh, bash, zsh, ksh, fish, csh, nu, xonsh and PowerShell, while `echo $PATH` does not. The
/// empty line is for a start file that ends in the middle of one.
const QUESTION: &str = "/bin/echo; /bin/echo asya-for-git-path-begins; /usr/bin/printenv PATH; /bin/echo asya-for-git-path-ends";
const BEGINS: &[u8] = b"\nasya-for-git-path-begins\n";
const ENDS: &[u8] = b"\nasya-for-git-path-ends\n";
/// By this variable a start file can leave out what is only for a terminal.
const ASKING: &str = "ASYA_FOR_GIT_ASKS_FOR_PATH";
/// More than this is no greeting.
const MOST: usize = 1024 * 1024;
/// How long the shell may take to end after it has answered.
const LEAVING: Duration = Duration::from_secs(5);

/// Why the `PATH` is not known.
#[derive(Debug, thiserror::Error)]
pub(super) enum NoAnswer {
    #[error("the shell could not be started: {0}")]
    NotStarted(io::Error),
    #[error("the shell could not be heard: {0}")]
    NotHeard(io::Error),
    #[error("the shell ended, or said too much, without an answer")]
    Nothing,
    #[error("the PATH of the shell has no folder in it")]
    Empty,
    #[error("the shell did not answer in time")]
    Late,
}

/// Starts `shell` in the folder `home` and gives its `PATH`.
pub(super) async fn ask(shell: &Path, home: &Path, patience: Duration) -> Result<OsString, NoAnswer> {
    let mut command = Command::new(shell);
    command.args(options(shell)).arg(QUESTION).env(ASKING, "1").current_dir(home);
    // What it complains about is about the terminal that is not there.
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut command = CommandWrap::from(command);
    // Without a terminal of ours: an interactive shell would wait for its turn there. On a Mac the app has let go of it ([`crate::tty`]), and a session would need `fork`.
    #[cfg(target_os = "macos")]
    command.wrap(ProcessGroup::leader());
    #[cfg(not(target_os = "macos"))]
    command.wrap(ProcessSession);
    let mut shell = Shell { child: command.spawn().map_err(NoAnswer::NotStarted)?, has_ended: false };
    let pipe = shell.child.stdout().take();
    let heard = match pipe {
        Some(pipe) => timeout(patience, listen(pipe)).await,
        None => Ok(Ok(None)),
    };
    // Nobody waits for its end: what it runs while it leaves is no matter of ours.
    tokio::spawn(shell.end(if heard.is_ok() { LEAVING } else { Duration::ZERO }));
    let path = heard.map_err(|_| NoAnswer::Late)?.map_err(NoAnswer::NotHeard)?.ok_or(NoAnswer::Nothing)?;
    whole_folders(&path).ok_or(NoAnswer::Empty)
}

/// The shell of an account, from a line as `/etc/passwd` has them, where it is the last part.
pub(super) fn of_account(line: &[u8]) -> Option<PathBuf> {
    let (_, shell) = str::from_utf8(line).ok()?.trim_end().rsplit_once(':')?;
    Some(PathBuf::from(shell)).filter(|shell| shell.is_absolute())
}

/// As a login shell and as one that is typed into, since people write their `PATH` into the start files of either, and then what it is to run.
fn options(shell: &Path) -> &'static [&'static str] {
    match shell.file_name().and_then(OsStr::to_str).unwrap_or_default() {
        // These take `-l` only alone.
        "csh" | "tcsh" => &["-i", "-c"],
        "pwsh" | "pwsh-preview" => &["-Login", "-Command"],
        _ => &["-i", "-l", "-c"],
    }
}

/// Listens until the answer is there, not until the end: something that a start file left running can hold the pipe open for ever.
async fn listen(mut pipe: impl AsyncRead + Unpin) -> io::Result<Option<OsString>> {
    let mut said = Vec::new();
    let mut part = vec![0; 8 * 1024];
    while said.len() <= MOST {
        let count = pipe.read(&mut part).await?;
        if count == 0 {
            break;
        }
        said.extend_from_slice(&part[..count]);
        if let Some(path) = between_the_marks(&said) {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

fn between_the_marks(said: &[u8]) -> Option<OsString> {
    let rest = &said[place_of(BEGINS, said)? + BEGINS.len()..];
    Some(OsString::from_vec(rest[..place_of(ENDS, rest)?].to_vec()))
}

fn place_of(mark: &[u8], text: &[u8]) -> Option<usize> {
    text.windows(mark.len()).position(|part| part == mark)
}

/// Only the folders with a whole path. Git runs in repositories of strangers, and any other one would be looked for in there.
fn whole_folders(path: &OsStr) -> Option<OsString> {
    let folders = path.as_bytes().split(|&byte| byte == b':').filter(|folder| folder.starts_with(b"/"));
    let whole = folders.collect::<Vec<_>>().join(&b':');
    (!whole.is_empty()).then(|| OsString::from_vec(whole))
}

/// It is ended with this, with everything of its own group: what a start file runs while the shell waits for it. A job that the shell put into a group of its own,
/// as an interactive one does in the background, goes on, and so does what went into a session of its own. Nothing waits for those.
struct Shell {
    child: Box<dyn ChildWrapper>,
    has_ended: bool,
}

impl Shell {
    async fn end(mut self, patience: Duration) {
        // Of the shell alone: what it leaves running on purpose goes on.
        if timeout(patience, self.child.inner_mut().wait()).await.is_err() {
            // It fails only if all of them are gone already.
            let _ = self.child.start_kill();
            let _ = self.child.inner_mut().wait().await;
        }
        self.has_ended = true;
    }
}

impl Drop for Shell {
    fn drop(&mut self) {
        if !self.has_ended {
            let _ = self.child.start_kill();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, time::Instant};

    use super::*;

    /// Longer than any of the shells below needs, also on a slow machine.
    const LONG: Duration = Duration::from_secs(30);

    /// A stand-in for a shell: its start files are `before`, then it does what it is told as `sh` does.
    fn shell(folder: &Path, before: &str) -> PathBuf {
        let (written, shell) = (folder.join("written"), folder.join("shell"));
        fs::write(&written, format!("#!/bin/sh\n{before}\nfor told; do :; done\neval \"$told\"\n")).unwrap();
        // A copy that this process never had open for writing: what is open so can't be started.
        let copy = "cp \"$0\" \"$1\" && chmod 755 \"$1\"";
        assert!(std::process::Command::new("sh").args(["-c", copy]).args([&written, &shell]).status().unwrap().success());
        shell
    }

    async fn asked(before: &str, patience: Duration) -> Result<String, NoAnswer> {
        let folder = tempfile::tempdir().unwrap();
        ask(&shell(folder.path(), before), folder.path(), patience).await.map(|path| path.into_string().unwrap())
    }

    #[tokio::test]
    async fn the_real_shell_of_every_unix_answers() {
        let path = ask(Path::new("/bin/sh"), Path::new("/"), LONG).await.unwrap();
        assert!(std::env::split_paths(&path).all(|folder| folder.is_absolute()));
    }

    #[tokio::test]
    async fn what_start_files_print_is_passed_over() {
        let before = "echo Welcome\necho 'PATH=/wrong'\nprintf 'no end of the line'\necho trouble >&2\nexport PATH='/opt/a b/bin:/usr/bin'";
        assert_eq!(asked(before, LONG).await.unwrap(), "/opt/a b/bin:/usr/bin");
        // Some put what is run into the title of the window.
        let title = format!("printf '\\033]2;%s\\007' '{QUESTION}'\nexport PATH=/usr/bin");
        assert_eq!(asked(&title, LONG).await.unwrap(), "/usr/bin");
    }

    #[tokio::test]
    async fn nothing_can_be_typed_and_it_says_who_asks() {
        let before = "read -r answer && exit 1\n[ \"$ASYA_FOR_GIT_ASKS_FOR_PATH\" = 1 ] || exit 1\nexport PATH=/usr/bin";
        assert_eq!(asked(before, LONG).await.unwrap(), "/usr/bin");
    }

    #[tokio::test]
    async fn what_goes_on_in_the_background_is_not_waited_for() {
        let began = Instant::now();
        assert_eq!(asked("sleep 20 &\nexport PATH=/usr/bin", LONG).await.unwrap(), "/usr/bin");
        assert!(began.elapsed() < Duration::from_secs(15));
    }

    #[tokio::test]
    async fn one_that_hangs_is_given_up_and_ended() {
        let folder = tempfile::tempdir().unwrap();
        let hanging = shell(folder.path(), "echo $$ > \"$(dirname \"$0\")/number\"\nexec sleep 60");
        assert!(matches!(ask(&hanging, folder.path(), Duration::from_secs(2)).await, Err(NoAnswer::Late)));
        let number = fs::read_to_string(folder.path().join("number")).unwrap();
        let runs =
            || std::process::Command::new("sh").args(["-c", "kill -0 \"$0\" 2> /dev/null", number.trim()]).status().unwrap().success();
        let began = Instant::now();
        while runs() {
            assert!(began.elapsed() < LONG, "it still runs");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    #[tokio::test]
    async fn without_an_answer_there_is_a_reason() {
        assert!(matches!(asked("exit 3", LONG).await, Err(NoAnswer::Nothing)));
        assert!(matches!(asked("unset PATH", LONG).await, Err(NoAnswer::Nothing)));
        assert!(matches!(asked("export PATH=.:bin", LONG).await, Err(NoAnswer::Empty)));
        assert!(matches!(ask(Path::new("/not/there"), Path::new("/"), LONG).await, Err(NoAnswer::NotStarted(_))));
    }

    #[tokio::test]
    async fn one_that_never_stops_talking_is_not_listened_to_for_ever() {
        assert!(listen(tokio::io::repeat(b'x')).await.unwrap().is_none());
    }

    #[test]
    fn only_whole_folders_are_taken() {
        let take = |path: &str| whole_folders(path.as_ref()).map(|path| path.into_string().unwrap());
        assert_eq!(take("/opt/homebrew/bin::.:/usr/bin:bin").as_deref(), Some("/opt/homebrew/bin:/usr/bin"));
        assert_eq!((take(""), take("."), take(":")), (None, None, None));
    }

    #[test]
    fn a_half_answer_is_none() {
        let whole = b"hello\nasya-for-git-path-begins\n/usr/bin\nasya-for-git-path-ends\n";
        assert_eq!(between_the_marks(whole).as_deref(), Some(OsStr::new("/usr/bin")));
        for end in 0..whole.len() {
            assert_eq!(between_the_marks(&whole[..end]), None, "{end}");
        }
    }

    #[test]
    fn the_account_names_its_shell_last() {
        let line = b"mara:********:501:20::0:0:Mara Lind:/Users/mara:/opt/homebrew/bin/fish\n";
        assert_eq!(of_account(line).as_deref(), Some(Path::new("/opt/homebrew/bin/fish")));
        for bad in [&b""[..], b"mara", b"mara:x:501:20:::", b"mara:x:fish", b"\xff:/bin/sh"] {
            assert_eq!(of_account(bad), None);
        }
    }

    #[test]
    fn each_shell_is_asked_in_its_way() {
        assert_eq!(options(Path::new("/bin/tcsh")), ["-i", "-c"]);
        assert_eq!(options(Path::new("/usr/local/bin/pwsh")), ["-Login", "-Command"]);
        for shell in ["/bin/zsh", "/bin/bash", "/opt/homebrew/bin/fish", "/opt/homebrew/bin/nu"] {
            assert_eq!(options(Path::new(shell)), ["-i", "-l", "-c"]);
        }
    }
}
