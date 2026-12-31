//! Windows: a named pipe that only this user opens, and nobody from another computer.

use std::{
    ffi::{OsStr, OsString},
    io,
    path::PathBuf,
};

use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};

#[path = "windows_rights.rs"]
mod rights;

/// `ERROR_NO_DATA`: the visitor has already left.
const LEFT: i32 = 232;

pub(super) struct Door {
    /// Without `\\.\pipe\`, which the program adds.
    name: OsString,
    path: String,
    /// The end that waits for the next visitor. There is always one, so that nobody else can take the name.
    waiting: NamedPipeServer,
}

impl Door {
    pub(super) fn open(name: &str) -> io::Result<Self> {
        let name = format!("asya-for-git-ask-{name}");
        let path = format!(r"\\.\pipe\{name}");
        let waiting = rights::create(ServerOptions::new().first_pipe_instance(true).reject_remote_clients(true), &path)?;
        Ok(Self { name: name.into(), path, waiting })
    }

    pub(super) fn address(&self) -> &OsStr {
        &self.name
    }

    pub(super) async fn next(&mut self) -> io::Result<NamedPipeServer> {
        loop {
            let came = self.waiting.connect().await;
            // An end that somebody came to serves nobody else, also when they left before they were heard. The next one is there before this one
            // is given up, so the name stays ours.
            let next = rights::create(ServerOptions::new().reject_remote_clients(true), &self.path)?;
            let used = std::mem::replace(&mut self.waiting, next);
            match came {
                Ok(()) => return Ok(used),
                Err(error) if error.raw_os_error() == Some(LEFT) => {}
                Err(error) => return Err(error),
            }
        }
    }
}

/// A path as `ssh` writes it. The one of Git for Windows says `/c/Users/mara` for `C:\Users\mara`.
pub(super) fn path(text: &str) -> PathBuf {
    let mut letters = text.chars();
    if let (Some('/'), Some(drive), Some('/')) = (letters.next(), letters.next(), letters.next())
        && drive.is_ascii_alphabetic()
    {
        return format!(r"{}:\{}", drive.to_ascii_uppercase(), letters.as_str().replace('/', r"\")).into();
    }
    text.into()
}

#[cfg(test)]
mod tests {
    use tokio::{
        io::{AsyncReadExt as _, AsyncWriteExt as _},
        net::windows::named_pipe::ClientOptions,
    };

    use super::*;

    /// The rights let the user in, for a second end too, and one who left at once is in nobody's way.
    #[tokio::test]
    async fn the_user_comes_in_every_time() {
        let name = format!("test-{}", std::process::id());
        let mut door = Door::open(&name).unwrap();
        let path = door.path.clone();
        drop(ClientOptions::new().open(&path).unwrap());
        let coming = tokio::spawn(async move {
            loop {
                // Busy until the place of the one who left is free.
                if let Ok(mut visitor) = ClientOptions::new().open(&path) {
                    visitor.write_all(b"x").await.unwrap();
                    return visitor;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        });
        let mut heard = [0];
        // The one who left may still be handed out, with nothing to read.
        while door.next().await.unwrap().read_exact(&mut heard).await.is_err() {}
        assert_eq!(&heard, b"x");
        coming.await.unwrap();
    }

    /// `icacls` and the like can't look at a pipe; .NET can.
    #[tokio::test]
    async fn nobody_else_has_rights() {
        let name = format!("rights-{}", std::process::id());
        let door = Door::open(&name).unwrap();
        let script = format!(
            "$p = New-Object System.IO.Pipes.NamedPipeClientStream('.', '{}', 'ReadWrite'); $p.Connect(5000); \
             $p.GetAccessControl().GetSecurityDescriptorSddlForm('Access')",
            door.address().to_string_lossy()
        );
        let said = tokio::process::Command::new("powershell.exe").args(["-NoProfile", "-Command", &script]).output().await.unwrap();
        let rights = String::from_utf8_lossy(&said.stdout).trim().to_owned();
        assert!(rights.starts_with("D:P(A;;") && rights.ends_with(";;;OW)") && rights.matches('(').count() == 1, "{rights} {said:?}");
    }

    #[test]
    fn paths_of_both_kinds_of_ssh() {
        assert_eq!(path("/c/Users/mara/.ssh/id"), PathBuf::from(r"C:\Users\mara\.ssh\id"));
        assert_eq!(path(r"C:\Users\mara/.ssh/id"), PathBuf::from(r"C:\Users\mara/.ssh/id"));
    }
}
