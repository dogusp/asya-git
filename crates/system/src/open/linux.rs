//! The desktop portal, which is there in and out of a sandbox and gets a file as an open one, so that nobody can put another in its place.
//! A desktop without a portal is asked by the older ways: the file manager's own interface, and `xdg-open`.

use std::path::Path;

use rustix::fs::{Mode, OFlags};
use url::Url;
use zbus::{Connection, Fd, Variant};

use super::OpenError;
use crate::{
    linux::{
        file_address, is_flatpak,
        portal::{self, Options, Refusal},
        session_bus,
    },
    programs::{Start, StartError, here::command},
};

const OPEN_URI: &str = "org.freedesktop.portal.OpenURI";

/// No window of ours to put a question above; the desktop puts it in the middle.
const NO_WINDOW: &str = "";

pub(super) async fn link(address: &Url, activation: Option<&str>) -> Result<(), OpenError> {
    let asked = match session_bus().await {
        Ok(bus) => link_on(&bus, address, activation).await,
        Err(error) => Err(error.into()),
    };
    or_else(asked, address.as_str(), activation).await
}

pub(super) async fn file(path: &Path, activation: Option<&str>) -> Result<(), OpenError> {
    let asked = match session_bus().await {
        Ok(bus) => file_on(&bus, "OpenFile", path, activation).await,
        Err(error) => Err(error.into()),
    };
    or_else(asked, &file_address(path), activation).await
}

pub(super) async fn folder(path: &Path, activation: Option<&str>) -> Result<(), OpenError> {
    let asked = match session_bus().await {
        Ok(bus) => folder_on(&bus, path, activation).await,
        Err(error) => Err(error.into()),
    };
    or_else(asked, &file_address(path), activation).await
}

pub(super) async fn show(path: &Path, activation: Option<&str>) -> Result<(), OpenError> {
    let asked = match session_bus().await {
        Ok(bus) => show_on(&bus, path, activation).await,
        Err(error) => Err(error.into()),
    };
    // At least the folder it is in.
    or_else(asked, &file_address(path.parent().unwrap_or(path)), activation).await
}

/// On Linux what runs is known by its beginning and its ending; the mark that it may run is on every file of some disks.
pub(super) fn would_run(_: &Path) -> bool {
    false
}

fn options(activation: Option<&str>) -> Options<'static> {
    activation.map(|token| ("activation_token", Variant::from(token.to_owned()))).into_iter().collect()
}

async fn link_on(bus: &Connection, address: &Url, activation: Option<&str>) -> Result<(), Refusal> {
    portal::request(bus, OPEN_URI, "OpenURI", options(activation), |options| (NO_WINDOW, address.as_str(), options)).await
}

async fn folder_on(bus: &Connection, path: &Path, activation: Option<&str>) -> Result<(), Refusal> {
    // To a portal a folder is a file as any other.
    match file_on(bus, "OpenFile", path, activation).await {
        Err(Refusal::Absent) if !is_flatpak() => manager_on(bus, "ShowFolders", path, activation).await,
        asked => asked,
    }
}

async fn show_on(bus: &Connection, path: &Path, activation: Option<&str>) -> Result<(), Refusal> {
    let own = path.to_owned();
    let is_link = tokio::task::spawn_blocking(move || own.is_symlink()).await.map_err(|error| Refusal::Failed(error.to_string()))?;
    // An open file is never the link itself, so the portal would show what it leads to, somewhere else.
    if let Some(folder) = path.parent().filter(|_| is_link) {
        return folder_on(bus, folder, activation).await;
    }
    match file_on(bus, "OpenDirectory", path, activation).await {
        Err(Refusal::Absent) if !is_flatpak() => manager_on(bus, "ShowItems", path, activation).await,
        asked => asked,
    }
}

async fn file_on(bus: &Connection, method: &'static str, path: &Path, activation: Option<&str>) -> Result<(), Refusal> {
    let own = path.to_owned();
    let opened = tokio::task::spawn_blocking(move || {
        // The portal wants a file it could read. One that only stands for the place is taken by `OpenDirectory`, for what the user may not read.
        rustix::fs::open(&own, OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC, Mode::empty())
            .or_else(|_| rustix::fs::open(&own, OFlags::PATH | OFlags::CLOEXEC, Mode::empty()))
    });
    let opened = opened.await.map_err(|error| Refusal::Failed(error.to_string()))?;
    let opened = opened.map_err(|error| Refusal::Failed(error.to_string()))?;
    portal::request(bus, OPEN_URI, method, options(activation), |options| (NO_WINDOW, Fd::from(&opened), options)).await
}

async fn manager_on(bus: &Connection, method: &'static str, path: &Path, activation: Option<&str>) -> Result<(), Refusal> {
    const NAME: &str = "org.freedesktop.FileManager1";
    let manager = zbus::Proxy::new(bus, NAME, "/org/freedesktop/FileManager1", NAME).await?;
    manager.call_method(method, &(vec![file_address(path)], activation.unwrap_or_default())).await?;
    Ok(())
}

/// What the desktop answered, or `xdg-open` if it has nobody to ask.
async fn or_else(asked: Result<(), Refusal>, address: &str, activation: Option<&str>) -> Result<(), OpenError> {
    match asked {
        Ok(()) => Ok(()),
        Err(Refusal::Dismissed) => Err(OpenError::Dismissed),
        Err(Refusal::Failed(why)) => Err(OpenError::Other(why)),
        Err(Refusal::Absent) if is_flatpak() => Err(OpenError::NoProgram),
        Err(Refusal::Absent) => xdg_open(address, activation).await,
    }
}

async fn xdg_open(address: &str, activation: Option<&str>) -> Result<(), OpenError> {
    let Some(program) = command("xdg-open") else {
        return Err(OpenError::NoProgram);
    };
    let mut start = Start::new(&program, [address.into()]);
    if let Some(token) = activation {
        // Wayland's and X11's name for the same.
        start.environment = vec![("XDG_ACTIVATION_TOKEN", token.to_owned()), ("DESKTOP_STARTUP_ID", token.to_owned())];
    }
    start.run().await.map_err(|error| match error {
        // From its manual: "A required tool could not be found", "The action failed".
        StartError::NoProgram(_) | StartError::Ended(Some(3)) => OpenError::NoProgram,
        error => OpenError::Other(error.to_string()),
    })
}

#[cfg(test)]
#[path = "linux_tests.rs"]
mod tests;
