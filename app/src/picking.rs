//! The system's own dialog for choosing a folder or a program. Both can always be typed as well, so a system without one only lacks the button.

use std::{
    path::PathBuf,
    sync::{Mutex, PoisonError},
};

use tokio::sync::oneshot;

#[cfg(target_os = "linux")]
pub(crate) use linux::ask;
#[cfg(not(target_os = "linux"))]
pub(crate) use other::ask;

/// What is chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wanted {
    Folder,
    Program,
}

/// What was chosen, none if the user chose nothing, or why there is no dialog.
pub(crate) type Answer = Result<Option<PathBuf>, String>;

/// Opens the dialog of Windows or macOS with a number, what is wanted, a title and a folder to begin at. False if there is none.
pub(crate) type Open = fn(i32, Wanted, &str, &str) -> bool;

/// The number of a dialog, and who waits for it.
type Asked = (i32, oneshot::Sender<Answer>);

/// Who waits for a dialog, by the number of the last one and of each.
static WAITING: Mutex<(i32, Vec<Asked>)> = Mutex::new((0, Vec::new()));

#[cfg_attr(target_os = "linux", allow(dead_code, reason = "the portal answers by itself"))]
fn begin() -> (i32, oneshot::Receiver<Answer>) {
    let (tell, answer) = oneshot::channel();
    let mut waiting = WAITING.lock().unwrap_or_else(PoisonError::into_inner);
    waiting.0 = waiting.0.wrapping_add(1);
    let number = waiting.0;
    waiting.1.push((number, tell));
    (number, answer)
}

/// The dialog with this number was closed. From any thread.
pub(crate) fn answered(number: i32, answer: Answer) {
    let mut waiting = WAITING.lock().unwrap_or_else(PoisonError::into_inner);
    let found = waiting.1.iter().position(|(of, _)| *of == number).map(|place| waiting.1.swap_remove(place));
    drop(waiting);
    if let Some((_, tell)) = found {
        // The dialog of ours that asked may be gone.
        let _ = tell.send(answer);
    }
}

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
    use zbus::{Connection, OwnedObjectPath, OwnedVariant, Proxy, Variant};

    use super::{Answer, Open, Wanted};

    const PORTAL: &str = "org.freedesktop.portal.Desktop";

    /// Asks the user. None if they chose none.
    pub(crate) async fn ask(_: Open, wanted: Wanted, title: String, start: PathBuf) -> Answer {
        ask_portal(wanted, &title, &start).await.map_err(|error| error.to_string())
    }

    async fn ask_portal(wanted: Wanted, title: &str, start: &Path) -> zbus::Result<Option<PathBuf>> {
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
        let options: HashMap<&str, Variant<'_>> = HashMap::from([
            ("handle_token", Variant::from(token.as_str())),
            ("directory", Variant::from(wanted == Wanted::Folder)),
            ("modal", Variant::from(true)),
            ("current_folder", Variant::from(folder)),
        ]);
        let portal = Proxy::new(&bus, PORTAL, "/org/freedesktop/portal/desktop", "org.freedesktop.portal.FileChooser").await?;
        let _: OwnedObjectPath = portal.call("OpenFile", &("", title, options)).await?;
        let Some(answer) = answers.next().await else { return Ok(None) };
        let body = answer.body();
        let (code, results): (u32, HashMap<String, OwnedVariant>) = body.deserialize()?;
        let chosen = results.get("uris").filter(|_| code == 0);
        let chosen = chosen.and_then(|uris| Vec::<String>::try_from(uris.try_clone().ok()?).ok()).unwrap_or_default();
        Ok(chosen.first().and_then(|uri| path_of(uri)))
    }

    /// The path of a `file://` address. Nothing else is on this computer.
    fn path_of(uri: &str) -> Option<PathBuf> {
        url::Url::parse(uri).ok().filter(|url| url.scheme() == "file")?.to_file_path().ok()
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn only_what_is_on_this_computer_is_taken() {
            assert_eq!(path_of("file:///boats/long%20bow"), Some("/boats/long bow".into()));
            assert_eq!([path_of("https://git.example/boats"), path_of("file://elsewhere/boats"), path_of("")], [None, None, None]);
        }
    }
}

/// Windows and macOS: their own dialogs, which `app/shims/folders_*` opens and which answer through [`answered`].
#[cfg(not(target_os = "linux"))]
mod other {
    use std::path::PathBuf;

    use super::{Answer, Open, Wanted};

    /// Asks the user. None if they chose none. It opens at once, so this is called on Qt's thread; what it gives is awaited elsewhere.
    #[allow(clippy::needless_pass_by_value, reason = "as on Linux, where the portal keeps them")]
    pub(crate) fn ask(open: Open, wanted: Wanted, title: String, start: PathBuf) -> impl Future<Output = Answer> + Send + 'static {
        let (number, answer) = super::begin();
        if !open(number, wanted, &title, &start.display().to_string()) {
            super::answered(number, Err("This system's dialog can't be opened.".into()));
        }
        async move { answer.await.unwrap_or(Ok(None)) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_dialog_gets_its_own_answer() {
        let ((first, mut of_first), (second, mut of_second)) = (begin(), begin());
        answered(second, Ok(Some("/boats".into())));
        assert_eq!(of_second.try_recv(), Ok(Ok(Some("/boats".into()))));
        assert!(of_first.try_recv().is_err());
        // Nobody waits for it any more.
        answered(second, Ok(None));
        drop(of_first);
        answered(first, Ok(None));
    }
}
