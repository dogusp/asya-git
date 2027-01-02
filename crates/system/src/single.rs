//! One running program. A second start hands over what it was started with, a folder or an address, and ends.
//!
//! | System | File | How |
//! | --- | --- | --- |
//! | Linux | `linux.rs` | the name of the application on the session bus, with the interface that desktops know (`org.freedesktop.Application`); without a bus as on the others |
//! | Windows, macOS | `door.rs` | a locked file says who is first, and a door (a pipe, a socket) with a key takes the message; both are in the user's own folder |
//!
//! Only programs of the same user reach it, and they are not trusted either: what comes is checked as what stands on a command line is.

use std::{
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use tokio::sync::mpsc;
use url::Url;

mod door;
#[cfg(target_os = "linux")]
mod linux;

/// The scheme of addresses that open Asya for Git.
pub const SCHEME: &str = "asya-for-git";

/// The longest address, in bytes.
const ADDRESS_MAX: usize = 2048;
/// The longest path as an address, in bytes: 4,096, each written as three.
const FOLDER_MAX: usize = 3 * 4096 + 16;
/// The longest token of a desktop.
const TOKEN_MAX: usize = 512;
/// How many requests wait until the window takes them.
const QUEUE: usize = 16;
/// How long a second start tries: the first may just be starting, or ending. The first ends in less than this.
pub const TRYING: Duration = Duration::from_secs(20);
const PAUSE: Duration = Duration::from_millis(50);

/// What the program is asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// Come to the front.
    Show,
    /// Open the repository in this folder. It is a whole path; whether there is anything is not said.
    OpenFolder(PathBuf),
    /// Open this address: `https`, or our own [`SCHEME`].
    OpenAddress(String),
}

/// It is neither a folder nor an address that is opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum BadRequest {
    /// Asya for Git has no options, and opens one thing at a time.
    #[error("give one folder or one address, and nothing else")]
    Arguments,
    /// Not `https` or our own scheme, too long, or with characters that belong in none.
    #[error("this address can't be opened")]
    Address,
    /// Not a path that can be written down.
    #[error("this folder can't be opened")]
    Folder,
    /// An address names a folder of another computer. Windows would sign in there with the user's password hash as soon as anybody looks at it, and a
    /// stranger can have written the address. Typed as `\\computer\folder` it is the user's own wish.
    #[error("this address is a folder on another computer")]
    Elsewhere,
}

impl Request {
    /// From the arguments of the command line, without the program's own name. `current` is the folder it was started in.
    ///
    /// # Errors
    ///
    /// [`BadRequest`].
    pub fn from_arguments(arguments: impl IntoIterator<Item = OsString>, current: &Path) -> Result<Self, BadRequest> {
        let mut arguments = arguments.into_iter();
        let Some(argument) = arguments.next() else { return Ok(Self::Show) };
        if arguments.next().is_some() || argument.is_empty() || argument.as_encoded_bytes().starts_with(b"-") {
            return Err(BadRequest::Arguments);
        }
        match argument.to_str() {
            Some(text) if text.contains("://") => Self::from_address(text),
            _ => Self::from_folder(&current.join(argument)),
        }
    }

    /// From an address, as a desktop or a Mac hands them over. `file://` is a folder, and only one of this computer.
    ///
    /// # Errors
    ///
    /// [`BadRequest`].
    pub fn from_address(text: &str) -> Result<Self, BadRequest> {
        match Self::parsed(text)? {
            url if url.scheme() == "file" => Self::from_folder(&folder_of_this_computer(&url)?),
            url => Self::from_other(text, url),
        }
    }

    fn parsed(text: &str) -> Result<Url, BadRequest> {
        // `Url` takes out line breaks and spaces around it; one that has some was not written by a program that means well.
        if text.len() > FOLDER_MAX || text.contains(|letter: char| letter.is_control() || letter.is_whitespace()) {
            return Err(BadRequest::Address);
        }
        Url::parse(text).map_err(|_| BadRequest::Address)
    }

    fn from_other(text: &str, url: Url) -> Result<Self, BadRequest> {
        match url.scheme() {
            "https" | SCHEME if text.len() <= ADDRESS_MAX => Ok(Self::OpenAddress(url.into())),
            _ => Err(BadRequest::Address),
        }
    }

    /// From a whole path. A file stands for the folder it lies in: who gives one means the repository around it.
    ///
    /// # Errors
    ///
    /// [`BadRequest`].
    pub fn from_folder(path: &Path) -> Result<Self, BadRequest> {
        // Before links are followed: a file that is a link belongs to where it lies.
        let path = if path.is_file() { path.parent().unwrap_or(path) } else { path };
        // Links and `..` are followed here, where what they mean is known. One that is not there is said by the window.
        let path = path.canonicalize().unwrap_or_else(|_| path.to_owned());
        #[cfg(windows)]
        let path = crate::programs::here::plain(&path);
        let is_good = path.is_absolute() && Url::from_file_path(&path).is_ok_and(|url| url.as_str().len() <= FOLDER_MAX);
        if is_good { Ok(Self::OpenFolder(path)) } else { Err(BadRequest::Folder) }
    }

    /// As it travels to the first program.
    fn to_address(&self) -> Option<String> {
        match self {
            Self::Show => None,
            // `from_folder` made sure that there is one.
            // The address of a share of this computer loses `localhost` when it is read, and what is left is no path. The number means the same and stays.
            Self::OpenFolder(path) => {
                Url::from_file_path(path).ok().map(|url| url.as_str().replacen("file://localhost/", "file://127.0.0.1/", 1))
            }
            Self::OpenAddress(address) => Some(address.clone()),
        }
    }

    /// What [`Request::to_address`] wrote. A folder of another computer can be among it: the user typed it where the second program was started.
    fn from_travelled(address: Option<&str>) -> Result<Self, BadRequest> {
        let Some(text) = address else { return Ok(Self::Show) };
        match Self::parsed(text)? {
            url if url.scheme() == "file" => Self::from_folder(&url.to_file_path().map_err(|()| BadRequest::Folder)?),
            url => Self::from_other(text, url),
        }
    }
}

/// The path of a `file` address that somebody else may have written. Nothing is looked at on the disk.
///
/// # Errors
///
/// [`BadRequest::Elsewhere`] if it names a computer; `localhost` is none. [`BadRequest::Folder`] if it is no path.
pub fn folder_of_this_computer(url: &Url) -> Result<PathBuf, BadRequest> {
    if url.scheme() != "file" {
        return Err(BadRequest::Folder);
    }
    if url.has_host() {
        return Err(BadRequest::Elsewhere);
    }
    let path = url.to_file_path().map_err(|()| BadRequest::Folder)?;
    // For the day on which `file:////computer/folder` gives one on Windows: today the first part has to be a drive.
    if is_elsewhere(&path) { Err(BadRequest::Elsewhere) } else { Ok(path) }
}

/// `\\computer\folder`, in any of the ways Windows writes it. There is no such path on the others.
fn is_elsewhere(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    matches!(path.components().next(), Some(Component::Prefix(prefix)) if !matches!(prefix.kind(), Prefix::Disk(_)))
}

/// What a second start handed over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arrived {
    /// What it was started for.
    pub request: Request,
    /// With this token the window may come to the front (Wayland, X11).
    pub activation: Option<String>,
}

/// Why it is not known who is first.
#[derive(Debug, thiserror::Error)]
pub enum SingleError {
    /// The first is there and does not answer.
    #[error("Asya for Git is already running and does not answer")]
    NotAnswering,
    /// Anything else, in the system's words.
    #[error("whether Asya for Git is already running can't be found out: {0}")]
    Other(#[from] io::Error),
}

/// Who this program is.
#[derive(Debug)]
pub enum Start {
    /// The first. It goes on, and hears of the others.
    First(Instance),
    /// Another one runs and has the request. This one ends.
    HandedOver,
}

/// The first program, until this is dropped.
#[derive(Debug)]
pub struct Instance {
    arrived: mpsc::Receiver<Arrived>,
    _place: Place,
}

#[derive(Debug)]
#[allow(dead_code, reason = "held, not read: dropping it gives the place free")]
enum Place {
    #[cfg(target_os = "linux")]
    Name(linux::Name),
    Door(door::Door),
}

impl Instance {
    /// What the next start hands over. `None` when no more can come.
    pub async fn next(&mut self) -> Option<Arrived> {
        self.arrived.recv().await
    }

    /// Takes nothing more, but stays the first: another start waits until this is dropped and is the first then. What was taken before still comes
    /// from [`Instance::next`], and after it `None`.
    pub fn stop_taking(&mut self) {
        self.arrived.close();
    }
}

/// Becomes the first program, or hands `request` to it. `state` is the folder of [`crate::folders::Folders::state`], which has to be there;
/// `activation` the token this program was started with, if the desktop gave one.
///
/// # Errors
///
/// [`SingleError`].
pub async fn claim(state: &Path, request: &Request, activation: Option<&str>) -> Result<Start, SingleError> {
    #[cfg(target_os = "linux")]
    if let Some(start) = linux::claim(crate::linux::session_builder(), request, activation).await? {
        return Ok(start);
    }
    door::claim(state, request, activation).await
}

/// A token of the desktop, if it looks like one.
pub(crate) fn token(token: Option<&str>) -> Option<String> {
    token.filter(|token| !token.is_empty() && token.len() <= TOKEN_MAX && !token.contains(char::is_control)).map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn from(arguments: &[&str]) -> Result<Request, BadRequest> {
        Request::from_arguments(arguments.iter().map(OsString::from), &std::env::temp_dir().canonicalize().unwrap())
    }

    #[test]
    fn a_command_line_is_one_folder_or_one_address() {
        assert_eq!(from(&[]), Ok(Request::Show));
        let current = tempfile::tempdir().unwrap();
        let folder = current.path().canonicalize().unwrap().join("a b%");
        std::fs::create_dir(&folder).unwrap();
        let opened = Request::from_arguments([OsString::from("a b%")], current.path()).unwrap();
        let Request::OpenFolder(path) = &opened else { panic!("{opened:?}") };
        assert_eq!(path.canonicalize().unwrap(), folder);
        assert_eq!(Request::from_travelled(opened.to_address().as_deref()), Ok(opened));
        for arguments in [&["--version"][..], &["-x"], &[""], &["a", "b"]] {
            assert_eq!(from(arguments), Err(BadRequest::Arguments), "{arguments:?}");
        }
    }

    #[test]
    fn a_file_stands_for_its_folder() {
        let yard = tempfile::tempdir().unwrap();
        let yard = yard.path().canonicalize().unwrap();
        std::fs::create_dir(yard.join("boat")).unwrap();
        std::fs::write(yard.join("boat/sail.txt"), "").unwrap();
        let folder = Request::from_folder(&yard.join("boat")).unwrap();
        assert_eq!(Request::from_arguments([OsString::from("boat/sail.txt")], &yard), Ok(folder.clone()));
        #[cfg(unix)]
        {
            std::fs::write(yard.join("elsewhere"), "").unwrap();
            std::os::unix::fs::symlink(yard.join("elsewhere"), yard.join("boat/link")).unwrap();
            assert_eq!(Request::from_folder(&yard.join("boat/link")), Ok(folder));
        }
        // What is not there is named as it was given, and the window says so.
        let Ok(Request::OpenFolder(gone)) = Request::from_folder(&yard.join("gone")) else { panic!() };
        assert!(gone.ends_with("gone"));
    }

    #[test]
    fn only_our_addresses_are_opened() {
        for address in ["https://example.org/a.git", "asya-for-git://open?url=https%3A%2F%2Fexample.org"] {
            assert_eq!(from(&[address]), Ok(Request::OpenAddress(address.to_owned())));
        }
        let long = format!("https://example.org/{}", "x".repeat(ADDRESS_MAX));
        for address in
            ["http://example.org", "javascript://x", "ssh://a@b/c", "https://a b", "https://a/\u{1b}", "https://a/\n", &long, "://"]
        {
            assert_eq!(from(&[address]), Err(BadRequest::Address), "{address}");
        }
    }

    /// Refused before anything looks at it, so this asks no computer of that name.
    #[test]
    fn a_folder_of_another_computer_is_not_opened_by_an_address() {
        for address in ["file://server.invalid/share", "file://server.invalid/", "file://192.0.2.1/share/a", "file://[2001:db8::1]/share"] {
            assert_eq!(from(&[address]), Err(BadRequest::Elsewhere), "{address}");
            assert_eq!(Request::from_address(address), Err(BadRequest::Elsewhere), "{address}");
        }
        #[cfg(windows)]
        for address in ["file:////server.invalid/share", r"file:\\server.invalid\share", "file:///%5C%5Cserver.invalid/share"] {
            assert!(Request::from_address(address).is_err(), "{address}");
        }
    }

    #[test]
    fn this_computer_has_two_names() {
        let folder = std::env::temp_dir().canonicalize().unwrap();
        #[cfg(windows)]
        let folder = crate::programs::here::plain(&folder);
        let address = String::from(Url::from_file_path(&folder).unwrap());
        let wanted = Ok(Request::OpenFolder(folder));
        assert_eq!(Request::from_address(&address), wanted);
        assert_eq!(Request::from_address(&address.replacen("file:///", "file://localhost/", 1)), wanted);
    }

    /// The share of this computer itself, which every Windows has: no other one is asked.
    #[cfg(windows)]
    #[test]
    fn a_share_that_was_typed_is_opened_and_travels() {
        let drive = std::env::temp_dir().to_str().unwrap()[..1].to_owned();
        let typed = format!(r"\\localhost\{drive}$\");
        let Ok(opened @ Request::OpenFolder(_)) = Request::from_arguments([OsString::from(typed)], &std::env::temp_dir()) else { panic!() };
        let address = opened.to_address().unwrap();
        let arrived = Request::from_travelled(Some(&address));
        let Ok(Request::OpenFolder(folder)) = arrived else { panic!("{address}: {arrived:?}") };
        assert!(folder.is_dir() && folder.to_str().unwrap().starts_with(r"\\127.0.0.1\"), "{folder:?}");
        assert!(is_elsewhere(Path::new(r"\\server\share")) && is_elsewhere(Path::new(r"\\?\UNC\server\share")));
        assert!(!is_elsewhere(Path::new(r"Z:\boats")));
    }

    #[test]
    fn a_token_is_short_and_plain() {
        assert_eq!(token(Some("gnome_TIME1")).as_deref(), Some("gnome_TIME1"));
        for bad in [None, Some(""), Some("a\nb"), Some("x".repeat(TOKEN_MAX + 1).as_str())] {
            assert_eq!(token(bad), None);
        }
    }

    proptest! {
        #[test]
        fn nothing_that_arrives_makes_it_panic(text in ".{0,80}") {
            let _ = Request::from_address(&text);
            let _ = from(&[&text]);
        }
    }
}
