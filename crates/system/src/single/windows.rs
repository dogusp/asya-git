//! A named pipe. Without rights of our own, Windows lets only the user, administrators and the system write to it; from other computers nobody.

use std::io;

use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions};

/// `ERROR_PIPE_BUSY`: another start is being heard.
const BUSY: i32 = 231;
/// `ERROR_NO_DATA`: whoever came has left again.
const LEFT: i32 = 232;

pub(super) struct Listener {
    address: String,
    /// The end that waits for the next visitor. There is always one, so that nobody else can take the name.
    waiting: NamedPipeServer,
}

impl Listener {
    pub(super) fn open() -> io::Result<Self> {
        let address = format!(r"\\.\pipe\{}-{}", crate::APP_NAME, super::random()?);
        let waiting = ServerOptions::new().first_pipe_instance(true).reject_remote_clients(true).create(&address)?;
        Ok(Self { address, waiting })
    }

    pub(super) fn address(&self) -> &str {
        &self.address
    }

    pub(super) async fn next(&mut self) -> io::Result<NamedPipeServer> {
        loop {
            let came = self.waiting.connect().await;
            // An end that somebody came to serves nobody else, also when they left before they were heard. The next one is there before this one
            // is given up, so the name stays ours.
            let next = ServerOptions::new().reject_remote_clients(true).create(&self.address)?;
            let used = std::mem::replace(&mut self.waiting, next);
            match came {
                Ok(()) => return Ok(used),
                Err(error) if error.raw_os_error() == Some(LEFT) => {}
                Err(error) => return Err(error),
            }
        }
    }
}

pub(super) async fn connect(address: &str) -> io::Result<NamedPipeClient> {
    loop {
        match ClientOptions::new().open(address) {
            // The caller has the limit.
            Err(error) if error.raw_os_error() == Some(BUSY) => tokio::time::sleep(super::PAUSE).await,
            done => return done,
        }
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    use super::*;

    #[tokio::test]
    async fn whoever_leaves_before_being_heard_closes_the_door_for_nobody() {
        let mut listener = Listener::open().unwrap();
        for _ in 0..3 {
            drop(connect(&listener.address).await.unwrap());
            let address = listener.address.clone();
            let mut visitor = tokio::spawn(async move {
                let mut door = connect(&address).await.unwrap();
                door.write_all(b"x").await.unwrap();
                // Stays until it was heard.
                let _ = door.read(&mut [0]).await;
            });
            let heard = async {
                loop {
                    let mut one = listener.next().await.unwrap();
                    let mut letter = [0];
                    // The one that left may still come first, with nothing to say.
                    if one.read(&mut letter).await.is_ok_and(|length| length == 1) {
                        return letter;
                    }
                }
            };
            assert_eq!(&tokio::time::timeout(crate::single::door::PATIENCE, heard).await.unwrap(), b"x");
            (&mut visitor).await.unwrap();
        }
    }
}
