//! A socket in a new folder that only the user can enter.

use std::{
    fs::DirBuilder,
    io,
    os::unix::fs::{DirBuilderExt as _, MetadataExt as _},
    path::PathBuf,
};

use tokio::net::{UnixListener, UnixStream};

pub(super) struct Listener {
    #[allow(clippy::struct_field_names, reason = "it is the listener of the system")]
    listener: UnixListener,
    address: String,
    folder: PathBuf,
    /// Who we are.
    user: u32,
}

impl Listener {
    pub(super) fn open() -> io::Result<Self> {
        // Not beside the other files: the address of a socket has room for about a hundred bytes, and a home folder can be longer.
        let folder = std::env::temp_dir().join(format!("{}-{}", crate::APP_NAME, super::random()?));
        DirBuilder::new().mode(0o700).create(&folder)?;
        let user = folder.metadata()?.uid();
        let socket = folder.join("door");
        let opened = socket
            .to_str()
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidFilename))
            .and_then(|address| Ok((UnixListener::bind(address)?, address.to_owned())));
        match opened {
            Ok((listener, address)) => Ok(Self { listener, address, folder, user }),
            Err(error) => {
                let _ = std::fs::remove_dir(&folder);
                Err(error)
            }
        }
    }

    pub(super) fn address(&self) -> &str {
        &self.address
    }

    pub(super) async fn next(&mut self) -> io::Result<UnixStream> {
        loop {
            let (visitor, _) = self.listener.accept().await?;
            if visitor.peer_cred().is_ok_and(|peer| peer.uid() == self.user) {
                return Ok(visitor);
            }
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        // What is left after a crash, the system clears with its other temporary files.
        let _ = std::fs::remove_file(&self.address);
        let _ = std::fs::remove_dir(&self.folder);
    }
}

pub(super) async fn connect(address: &str) -> io::Result<UnixStream> {
    UnixStream::connect(address).await
}
