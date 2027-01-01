//! The system's own dialog for choosing a folder. A folder can always be typed as well, so a system without one only lacks the button.

#[cfg(target_os = "linux")]
pub(crate) use linux::{IS_THERE, folder};
#[cfg(not(target_os = "linux"))]
pub(crate) use other::{IS_THERE, folder};

/// The portal of the desktop.
#[cfg(target_os = "linux")]
mod linux {
    use std::{
        collections::HashMap,
        os::unix::ffi::OsStrExt as _,
        path::{Path, PathBuf},
        sync::atomic::{AtomicU32, Ordering},
    };

    use futures_util::StreamExt as _;
    use zbus::{
        Connection, Proxy,
        zvariant::{OwnedObjectPath, OwnedValue, Value},
    };

    pub(crate) const IS_THERE: bool = true;
    const PORTAL: &str = "org.freedesktop.portal.Desktop";

    /// Asks the user. None if they chose none.
    pub(crate) async fn folder(title: String, start: PathBuf) -> Result<Option<PathBuf>, String> {
        ask(&title, &start).await.map_err(|error| error.to_string())
    }

    async fn ask(title: &str, start: &Path) -> zbus::Result<Option<PathBuf>> {
        static LAST: AtomicU32 = AtomicU32::new(0);
        let bus = Connection::session().await?;
        let token = format!("asya_for_git_{}", LAST.fetch_add(1, Ordering::Relaxed));
        // The portal answers at a path that both sides know before it is asked, so that no answer is missed.
        let sender = bus.unique_name().map(|name| name.trim_start_matches(':').replace('.', "_")).unwrap_or_default();
        let path = format!("/org/freedesktop/portal/desktop/request/{sender}/{token}");
        let request = Proxy::new(&bus, PORTAL, path, "org.freedesktop.portal.Request").await?;
        let mut answers = request.receive_signal("Response").await?;

        let mut folder = start.as_os_str().as_bytes().to_vec();
        folder.push(0);
        let options: HashMap<&str, Value<'_>> = HashMap::from([
            ("handle_token", Value::from(token.as_str())),
            ("directory", Value::from(true)),
            ("modal", Value::from(true)),
            ("current_folder", Value::from(folder)),
        ]);
        let portal = Proxy::new(&bus, PORTAL, "/org/freedesktop/portal/desktop", "org.freedesktop.portal.FileChooser").await?;
        let _: OwnedObjectPath = portal.call("OpenFile", &("", title, options)).await?;
        let Some(answer) = answers.next().await else { return Ok(None) };
        let body = answer.body();
        let (code, results): (u32, HashMap<String, OwnedValue>) = body.deserialize()?;
        let chosen = results.get("uris").filter(|_| code == 0);
        let chosen = chosen.and_then(|uris| Vec::<String>::try_from(uris.try_clone().ok()?).ok()).unwrap_or_default();
        Ok(chosen.first().and_then(|uri| path_of(uri)))
    }

    /// The folder of a `file://` address. Nothing else is a folder of this computer.
    fn path_of(uri: &str) -> Option<PathBuf> {
        url::Url::parse(uri).ok().filter(|url| url.scheme() == "file")?.to_file_path().ok()
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn only_a_folder_of_this_computer_is_taken() {
            assert_eq!(path_of("file:///boats/long%20bow"), Some("/boats/long bow".into()));
            assert_eq!([path_of("https://git.example/boats"), path_of("file://elsewhere/boats"), path_of("")], [None, None, None]);
        }
    }
}

/// Windows and macOS: their dialogs need a shim of their own, which is not there; the button is not shown and the folder is typed.
#[cfg(not(target_os = "linux"))]
mod other {
    use std::path::PathBuf;

    pub(crate) const IS_THERE: bool = false;

    #[allow(clippy::unused_async, reason = "as on Linux")]
    pub(crate) async fn folder(_title: String, _start: PathBuf) -> Result<Option<PathBuf>, String> {
        Err("This system's dialog for folders can't be opened.".into())
    }
}
