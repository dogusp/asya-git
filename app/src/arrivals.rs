//! What the app was started for, by the first start or by a later one that handed over: a folder or an address. It waits here until somebody can
//! open it.
//!
//! What is dropped on the window comes here too and goes the same way, but only folders and files of this computer do: an address that is dragged out
//! of a browser would open something that nobody asked for.

use std::{
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

use asya_for_git_core::Core;
use asya_for_git_system::single::{self, Arrived, BadRequest, Instance, Request};
use tokio::sync::oneshot;
use url::Url;

use crate::{
    desk::{self, News},
    notices::{self, Banner, Kind},
    open,
};

/// More than this were not started by one user on purpose.
const WAITING: usize = 16;

/// A longer list of what is dropped is not read. It has room for some ten thousand files.
const LIST_MAX: usize = 1024 * 1024;
/// So many names are in a sentence, and the rest is a number.
const NAMES: usize = 3;
/// What file managers write for a folder in the network that is none of this computer's disks, beside `file` with the name of a computer.
const IN_THE_NETWORK: [&str; 9] = ["smb", "sftp", "nfs", "afp", "ftp", "dav", "davs", "webdav", "webdavs"];
/// Looking at one would sign the user in at a computer that whoever made the list has chosen. Who chooses the folder in the dialog has chosen it.
const ELSEWHERE: &str = "What you dropped is on another computer. Choose it with File, Add local repository.";

type Opener = Box<dyn Fn(Request) + Send>;

#[derive(Default)]
struct Arrivals {
    waiting: Vec<Request>,
    opener: Option<Opener>,
}

static ARRIVALS: Mutex<Arrivals> = Mutex::new(Arrivals { waiting: Vec::new(), opener: None });

/// `opener` gets every folder and address from now on, those that wait already first. It must not wait for anything. They come from outside: an
/// address is checked again by whoever opens it, and nothing is cloned without the user's word.
pub fn open_with(opener: impl Fn(Request) + Send + 'static) {
    ARRIVALS.lock().unwrap_or_else(PoisonError::into_inner).open_with(Box::new(opener));
}

pub(crate) fn take(request: Request) {
    ARRIVALS.lock().unwrap_or_else(PoisonError::into_inner).take(request);
}

/// An address from the system, as a Mac hands them over.
pub(crate) fn take_address(address: &str) {
    match Request::from_address(address) {
        Ok(request) => {
            take(request);
            desk::news().tell(&News::Front(None));
        }
        Err(error) => refuse(error),
    }
}

/// Says that it can't be opened. The text itself is not repeated: anybody can have written it.
pub(crate) fn refuse(error: BadRequest) {
    tracing::warn!(%error, "not opened");
    notices::show(Banner::new(Kind::Warning, sentence(error)));
}

/// What was wrong, for the user.
pub(crate) const fn sentence(error: BadRequest) -> &'static str {
    match error {
        BadRequest::Arguments => "Asya for Git was started with something it does not know. It opens one folder or one address at a time.",
        BadRequest::Address => "Asya for Git was started with an address it can't open. It opens addresses that begin with https.",
        BadRequest::Folder => "Asya for Git was started with a folder it can't open.",
        BadRequest::Elsewhere => {
            "Asya for Git was started with the address of a folder on another computer. Choose the folder with File, Add local repository."
        }
    }
}

/// How many folders and files of this computer are in `list`, the `text/uri-list` of what hangs over the window. Nothing is looked at on the disk: this is
/// asked while it moves.
pub(crate) fn count_dropped(list: &str) -> usize {
    dropped(list).here.len()
}

/// Whether nothing in `list` can be opened, but something in it is a folder on another computer. Then the window says so, and [`open_dropped`] how to go on.
pub(crate) fn is_dropped_from_elsewhere(list: &str) -> bool {
    let dropped = dropped(list);
    dropped.here.is_empty() && dropped.is_more_elsewhere
}

/// Opens what was dropped: one folder as if the app were started with it; of several each goes into the list, and the first one opens.
pub(crate) fn open_dropped(list: &str) {
    let Dropped { here: paths, is_more_elsewhere } = dropped(list);
    if is_more_elsewhere {
        tracing::info!("something of another computer was dropped and not looked at");
        notices::show(Banner::new(Kind::Warning, ELSEWHERE));
    }
    if paths.is_empty() {
        return;
    }
    tracing::info!(count = paths.len(), "dropped on the window");
    desk::spawn(async move {
        // A disk in the network can take its time.
        let folders = match tokio::task::spawn_blocking(move || folders_of(&paths)).await {
            Ok(folders) => folders,
            Err(error) => return tracing::error!(%error, "what was dropped could not be looked at"),
        };
        match &folders[..] {
            [] => notices::show(Banner::new(Kind::Warning, "What you dropped can't be opened. Drop the folder of a repository.")),
            [folder] => take(Request::OpenFolder(folder.clone())),
            several => {
                if let Some(core) = open::core() {
                    add_all(core, several).await;
                }
            }
        }
    });
    desk::news().tell(&News::Front(None));
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Dropped {
    here: Vec<PathBuf>,
    is_more_elsewhere: bool,
}

/// The list is in the form of RFC 2483: one address a line, and lines with `#` say something about it. A drive of Windows that leads into the network has
/// its letter in the address and is one of this computer: the user connected it.
fn dropped(list: &str) -> Dropped {
    let mut dropped = Dropped::default();
    if list.len() > LIST_MAX {
        return dropped;
    }
    for address in list.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#')) {
        let Ok(url) = Url::parse(address) else { continue };
        match single::folder_of_this_computer(&url) {
            Ok(path) => dropped.here.push(path),
            Err(BadRequest::Elsewhere) => dropped.is_more_elsewhere = true,
            Err(_) => dropped.is_more_elsewhere |= IN_THE_NETWORK.contains(&url.scheme()),
        }
    }
    dropped
}

/// Each folder once, a file by the folder it lies in. **This looks at the disk.**
fn folders_of(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut folders = Vec::new();
    for path in paths {
        match Request::from_folder(path) {
            Ok(Request::OpenFolder(folder)) if !folders.contains(&folder) => folders.push(folder),
            _ => {}
        }
    }
    folders
}

async fn add_all(core: &Core, folders: &[PathBuf]) {
    let (mut added, mut refused) = (Vec::new(), Vec::new());
    for folder in folders {
        match core.add(folder).await {
            Ok(id) if !added.contains(&id) => added.push(id),
            Ok(_) => {}
            Err(failure) => {
                tracing::warn!(kind = ?failure.kind, "one of the dropped folders was not added");
                refused.push(folder.as_path());
            }
        }
    }
    if let Some(first) = added.first() {
        open::open(*first);
    }
    if refused.is_empty() {
        // Two folders of one repository are nothing to tell of.
        if added.len() > 1 {
            notices::show(Banner::new(Kind::Done, format!("{} repositories are in the list now.", added.len())));
        }
    } else {
        notices::show(Banner::new(Kind::Warning, not_added(&refused)));
    }
}

fn not_added(folders: &[&Path]) -> String {
    let name = |folder: &&Path| folder.file_name().unwrap_or(folder.as_os_str()).to_string_lossy().into_owned();
    let mut names = folders.iter().take(NAMES).map(name).collect::<Vec<_>>().join(", ");
    if folders.len() > NAMES {
        names.push_str(&format!(" and {} more", folders.len() - NAMES));
    }
    format!("Not added to the list: {names}. Drop one of them alone to see why.")
}

/// Takes what later starts hand over, until the window is gone: `closed` is sent or dropped then. The instance comes back and is the first until it is
/// dropped, but takes nothing more, so that a start during the end waits for it and has its window.
pub(crate) async fn follow(mut instance: Instance, mut closed: oneshot::Receiver<()>) -> Instance {
    loop {
        let Arrived { request, activation } = tokio::select! {
            arrived = instance.next() => match arrived {
                Some(arrived) => arrived,
                None => break,
            },
            _ = &mut closed => break,
        };
        take(request);
        desk::news().tell(&News::Front(activation));
    }
    instance.stop_taking();
    if instance.next().await.is_some() {
        tracing::warn!("a start came in the moment the window closed");
    }
    instance
}

impl Arrivals {
    fn open_with(&mut self, opener: Opener) {
        self.waiting.drain(..).for_each(&opener);
        self.opener = Some(opener);
    }

    fn take(&mut self, request: Request) {
        // To come to the front is the window's own matter.
        if request == Request::Show {
            return;
        }
        match &self.opener {
            Some(opener) => opener(request),
            None if self.waiting.len() < WAITING => self.waiting.push(request),
            None => tracing::warn!("too much to open at once"),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    #[test]
    fn what_comes_early_waits() {
        let mut arrivals = Arrivals::default();
        let request = |name: &str| Request::OpenAddress(format!("https://example.org/{name}"));
        arrivals.take(request("a"));
        arrivals.take(Request::Show);
        arrivals.take(request("b"));
        let (sender, opened) = mpsc::channel();
        arrivals.open_with(Box::new(move |request| sender.send(request).unwrap()));
        arrivals.take(request("c"));
        assert_eq!(opened.try_iter().collect::<Vec<_>>(), [request("a"), request("b"), request("c")]);
    }

    #[test]
    fn what_is_wrong_is_said_in_whole_sentences() {
        for error in [BadRequest::Arguments, BadRequest::Address, BadRequest::Folder, BadRequest::Elsewhere] {
            assert!(sentence(error).starts_with("Asya for Git was started with ") && sentence(error).ends_with('.'));
        }
    }

    /// The address of a folder of this computer, in the form each system has.
    fn address(path: &Path) -> String {
        Url::from_file_path(path).unwrap().into()
    }

    #[test]
    fn only_what_is_on_this_computer_is_dropped() {
        let here = std::env::temp_dir();
        let (one, two) = (here.join("a b%"), here.join("sail.txt"));
        let list = format!("# from somewhere\r\n{}\r\nhttps://example.org/a.git\r\n\r\n{}\r\n", address(&one), address(&two));
        assert_eq!(dropped(&list), Dropped { here: vec![one, two], is_more_elsewhere: false });
        assert_eq!(count_dropped(&list), 2);
        // The last one is what a failed transfer of the portal leaves.
        for nothing in ["", "hello", "/home/mara", "https://example.org/a.git", "data:,x", "asya-for-git://open?url=x", "0123456789"] {
            assert_eq!(count_dropped(nothing), 0, "{nothing}");
            assert!(!is_dropped_from_elsewhere(nothing), "{nothing}");
        }
        assert_eq!(count_dropped(&format!("{}\n", address(&here)).repeat(LIST_MAX)), 0);
    }

    /// Windows signs in at the other computer as soon as such a path is looked at, and anybody can have written the address.
    #[test]
    fn what_is_on_another_computer_is_told_and_never_looked_at() {
        for elsewhere in
            ["file://nas.invalid/boats/lamp", "file://192.0.2.1/boats", "smb://nas.invalid/boats", "webdavs://nas.invalid/boats"]
        {
            assert_eq!(dropped(elsewhere), Dropped { here: Vec::new(), is_more_elsewhere: true }, "{elsewhere}");
            assert!(is_dropped_from_elsewhere(elsewhere));
            // Beside one that is here it does not hold that one up.
            let here = std::env::temp_dir();
            let list = format!("{elsewhere}\r\n{}\r\n", address(&here));
            assert_eq!(dropped(&list), Dropped { here: vec![here], is_more_elsewhere: true });
            assert!(!is_dropped_from_elsewhere(&list));
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_drive_with_a_letter_is_of_this_computer() {
        // As Qt writes what Explorer gives for a drive that leads into the network.
        assert_eq!(dropped("file:///Z:/boats/a%20b\r\n").here, [Path::new(r"Z:\boats\a b")]);
        for path in ["file:////nas.invalid/boats", r"file:\\nas.invalid\boats", "file:///%5C%5Cnas.invalid/boats"] {
            assert_eq!(count_dropped(path), 0, "{path}");
        }
    }

    #[test]
    fn files_of_one_folder_are_that_folder_once() {
        let yard = tempfile::tempdir().unwrap();
        let yard = yard.path();
        for boat in ["lamp", "oar"] {
            std::fs::create_dir(yard.join(boat)).unwrap();
            std::fs::write(yard.join(boat).join("one"), "").unwrap();
            std::fs::write(yard.join(boat).join("two"), "").unwrap();
        }
        let paths = ["lamp/one", "lamp", "oar/two", "lamp/two"].map(|name| yard.join(name));
        let folders = folders_of(&paths);
        assert_eq!(folders.iter().map(|folder| folder.file_name().unwrap()).collect::<Vec<_>>(), ["lamp", "oar"]);
    }

    #[test]
    fn what_was_not_added_is_named() {
        let folders: Vec<_> = ["/a/one", "/a/two", "/three", "/four", "/five"].iter().map(Path::new).collect();
        assert_eq!(not_added(&folders[..1]), "Not added to the list: one. Drop one of them alone to see why.");
        assert_eq!(not_added(&folders), "Not added to the list: one, two, three and 2 more. Drop one of them alone to see why.");
    }

    #[test]
    fn it_does_not_pile_up() {
        let mut arrivals = Arrivals::default();
        for number in 0..100 {
            arrivals.take(Request::OpenFolder(format!("/{number}").into()));
        }
        assert_eq!(arrivals.waiting.len(), WAITING);
    }
}
