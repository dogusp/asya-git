//! Linux and macOS: a socket in a new folder that only the user can enter.

use std::{
    env,
    ffi::OsStr,
    fs::DirBuilder,
    io,
    os::unix::fs::{DirBuilderExt as _, MetadataExt as _},
    path::PathBuf,
};

use tokio::net::{UnixListener, UnixStream};

pub(super) struct Door {
    listener: UnixListener,
    folder: PathBuf,
    socket: PathBuf,
    /// Who we are.
    user: u32,
}

impl Door {
    pub(super) fn open(name: &str) -> io::Result<Self> {
        // Short names: the address of a socket has room for about a hundred bytes.
        let folder = place().join(format!("asya-{name}"));
        DirBuilder::new().mode(0o700).create(&folder)?;
        let socket = folder.join("ask");
        match folder.metadata().and_then(|it| Ok((UnixListener::bind(&socket)?, it.uid()))) {
            Ok((listener, user)) => Ok(Self { listener, folder, socket, user }),
            Err(error) => {
                let _ = std::fs::remove_dir(&folder);
                Err(error)
            }
        }
    }

    pub(super) fn address(&self) -> &OsStr {
        self.socket.as_os_str()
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

impl Drop for Door {
    fn drop(&mut self) {
        // What is left after a crash, the system clears with its other temporary files.
        let _ = std::fs::remove_file(&self.socket);
        let _ = std::fs::remove_dir(&self.folder);
    }
}

/// The folder of the session (XDG Base Directory Specification), else that for temporary files. Inside a Flatpak, `app/<id>` in it is the part that the
/// host, where `git` may run, sees under the same path.
fn place() -> PathBuf {
    let session = env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|folder| folder.is_absolute());
    let places = [env::var_os("FLATPAK_ID").and_then(|id| Some(session.as_ref()?.join("app").join(id))), session.clone()];
    places.into_iter().flatten().find(|folder| folder.is_dir()).unwrap_or_else(env::temp_dir)
}

/// A path as `ssh` writes it.
pub(super) fn path(text: &str) -> PathBuf {
    text.into()
}
