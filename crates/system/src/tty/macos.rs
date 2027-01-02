//! `TIOCNOTTY` (tty(4)). Started programs take over that there is none.
#![allow(unsafe_code, reason = "no safe interface has this request; it takes no argument and touches no memory")]

use std::{fs::File, io};

use rustix::ioctl::{NoArg, Opcode, ioctl, opcode};

const TIOCNOTTY: Opcode = opcode::none(b't', 113);

pub(super) fn leave() -> io::Result<()> {
    // It can't be opened if there is none, as when Finder started the app.
    let Ok(terminal) = File::open("/dev/tty") else { return Ok(()) };
    // SAFETY: the number is that of `sys/ttycom.h`, `_IO('t', 113)`, a request without an argument.
    unsafe { ioctl(&terminal, NoArg::<TIOCNOTTY>::new()) }?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failing step of a test is a failing test")]

    use std::process::{Command, Stdio};

    use super::*;

    const INSIDE: &str = "ASYA_FOR_GIT_TEST_HAS_TERMINAL";

    /// `script` gives it a terminal. The shell between them is the first program there, which can't let go of it.
    #[test]
    fn nothing_that_is_started_has_the_terminal() {
        let asks = || Command::new("/bin/sh").args(["-c", ": < /dev/tty"]).stderr(Stdio::null()).status().unwrap().success();
        if std::env::var_os(INSIDE).is_some() {
            assert!(asks(), "there is a terminal to let go of");
            leave().unwrap();
            assert!(!asks() && File::open("/dev/tty").is_err());
            leave().unwrap();
            return;
        }
        let mut script = Command::new("/usr/bin/script");
        script.args([
            "-q",
            "/dev/null",
            "/bin/sh",
            "-c",
            "\"$0\" --exact tty::macos::tests::nothing_that_is_started_has_the_terminal; exit $?",
        ]);
        let ended = script.arg(std::env::current_exe().unwrap()).env(INSIDE, "1").stdin(Stdio::null()).output().unwrap();
        let said = String::from_utf8_lossy(&ended.stdout);
        assert!(ended.status.success() && said.contains("1 passed"), "{said}");
    }
}
