//! Links, files and folders in the programs the user has for them.
//!
//! A repository is written by strangers. So only `https` links are opened, and a file that the system would run is shown in its folder instead
//! (docs/ARCHITECTURE.md §6): the user can still start it there, and then it is they who do.

use std::{
    fs::File,
    io::Read as _,
    path::{Path, PathBuf},
};

use url::Url;

#[cfg(target_os = "linux")]
#[path = "open/linux.rs"]
mod here;
#[cfg(target_os = "macos")]
#[path = "open/macos.rs"]
mod here;
#[cfg(windows)]
#[path = "open/windows.rs"]
mod here;

/// The longest address that is opened, in bytes.
const ADDRESS_MAX: usize = 8 * 1024;

/// What became of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opened {
    /// Its program has it.
    Opened,
    /// It is a program or a script itself, or could be one: it is shown in its folder.
    Shown,
}

/// Why something was not opened.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OpenError {
    /// It is no address that begins with `https://`.
    #[error("only links that begin with https:// are opened")]
    NotALink,
    /// The path is not a whole one.
    #[error("the whole path is needed")]
    NotWhole,
    /// It is not there, or can't be looked at.
    #[error("it is not there any more")]
    Gone,
    /// The system knows no program for it.
    #[error("this computer has no program for it")]
    NoProgram,
    /// The user closed the system's question which program it should be.
    #[error("no program was chosen")]
    Dismissed,
    /// Anything else, in the system's words.
    #[error("{0}")]
    Other(String),
}

/// Opens a web address in the browser. `activation` is the token of Wayland or X11 with which the browser may come to the front.
///
/// # Errors
///
/// [`OpenError`].
pub async fn link(address: &str, activation: Option<&str>) -> Result<(), OpenError> {
    here::link(&checked(address)?, activation).await
}

/// Opens a folder in the file manager.
///
/// # Errors
///
/// [`OpenError`].
pub async fn folder(path: &Path, activation: Option<&str>) -> Result<(), OpenError> {
    let path = there(path).await?;
    let own = path.clone();
    let is_folder = looked(move || own.is_dir()).await?;
    if is_folder { here::folder(&path, activation).await } else { here::show(&path, activation).await }
}

/// Shows a file or folder in the file manager: its folder, with it selected. On Linux the folder of a link is opened without that, as a portal
/// can select only what the link leads to.
///
/// # Errors
///
/// [`OpenError`].
pub async fn show(path: &Path, activation: Option<&str>) -> Result<(), OpenError> {
    // A link itself is shown, not what it leads to.
    if !path.is_absolute() {
        return Err(OpenError::NotWhole);
    }
    let own = path.to_owned();
    if !looked(move || own.symlink_metadata().is_ok()).await? {
        return Err(OpenError::Gone);
    }
    here::show(path, activation).await
}

/// Opens a file with the program the user has for it, or shows it if it would run.
///
/// # Errors
///
/// [`OpenError`].
pub async fn file(path: &Path, activation: Option<&str>) -> Result<Opened, OpenError> {
    // What a link leads to is what would run.
    let path = there(path).await?;
    let looked_at = path.clone();
    let runs = looked(move || could_run(&looked_at)).await?;
    if runs {
        here::show(&path, activation).await?;
        return Ok(Opened::Shown);
    }
    here::file(&path, activation).await?;
    Ok(Opened::Opened)
}

fn checked(address: &str) -> Result<Url, OpenError> {
    let url = Url::parse(address).map_err(|_| OpenError::NotALink)?;
    // A name before the host makes `https://github.com@evil.example` look like another place.
    let is_plain = url.scheme() == "https" && url.has_host() && url.username().is_empty() && url.password().is_none();
    if is_plain && url.as_str().len() <= ADDRESS_MAX { Ok(url) } else { Err(OpenError::NotALink) }
}

/// The path with all links followed.
async fn there(path: &Path) -> Result<PathBuf, OpenError> {
    if !path.is_absolute() {
        return Err(OpenError::NotWhole);
    }
    let path = path.to_owned();
    looked(move || path.canonicalize()).await?.map_err(|_| OpenError::Gone)
}

/// Runs `look`, which waits for the disk, on a thread that may wait.
async fn looked<T: Send + 'static>(look: impl FnOnce() -> T + Send + 'static) -> Result<T, OpenError> {
    tokio::task::spawn_blocking(look).await.map_err(|error| OpenError::Other(error.to_string()))
}

/// Endings of what one system or another runs, installs, mounts or follows somewhere else. One list for all three: a repository comes from any of
/// them, and what is harmless here is still only shown instead of opened.
const RUNNING: &[&str] = &[
    "accda",
    "accdb",
    "accde",
    "accdr",
    "ace",
    "action",
    "ade",
    "adp",
    "apk",
    "app",
    "appimage",
    "appinstaller",
    "application",
    "appref-ms",
    "appx",
    "appxbundle",
    "bas",
    "bash",
    "bat",
    "cab",
    "chm",
    "class",
    "cmd",
    "com",
    "command",
    "cpl",
    "crx",
    "csh",
    "csproj",
    "deb",
    "desktop",
    "diagcab",
    "dll",
    "dmg",
    "docm",
    "dotm",
    "dylib",
    "exe",
    "fileloc",
    "fish",
    "flatpak",
    "flatpakref",
    "flatpakrepo",
    "fsproj",
    "gadget",
    "hlp",
    "hta",
    "img",
    "inetloc",
    "inf",
    "ins",
    "iqy",
    "iso",
    "isp",
    "jar",
    "jnlp",
    "job",
    "js",
    "jse",
    "ksh",
    "library-ms",
    "lnk",
    "lua",
    "mdb",
    "mde",
    "mht",
    "mhtml",
    "mjs",
    "mobileconfig",
    "mpkg",
    "msc",
    "msh",
    "msi",
    "msix",
    "msixbundle",
    "msp",
    "mst",
    "msu",
    "ocx",
    "one",
    "php",
    "pif",
    "pkg",
    "pl",
    "potm",
    "ppam",
    "ppsm",
    "pptm",
    "prefpane",
    "ps1",
    "ps1xml",
    "ps2",
    "psc1",
    "psd1",
    "psm1",
    "pxd",
    "py",
    "pyc",
    "pyo",
    "pyw",
    "pyz",
    "pyzw",
    "rb",
    "rdp",
    "reg",
    "rgs",
    "rpm",
    "run",
    "saver",
    "scf",
    "scpt",
    "scptd",
    "scr",
    "sct",
    "search-ms",
    "searchconnector-ms",
    "service",
    "settingcontent-ms",
    "sh",
    "shb",
    "shs",
    "slk",
    "sln",
    "snap",
    "so",
    "sys",
    "tcl",
    "terminal",
    "theme",
    "themepack",
    "tool",
    "udl",
    "url",
    "vb",
    "vbe",
    "vbproj",
    "vbs",
    "vcxproj",
    "vhd",
    "vhdx",
    "vsix",
    "webloc",
    "website",
    "workflow",
    "ws",
    "wsb",
    "wsc",
    "wsf",
    "wsh",
    "xbap",
    "xla",
    "xlam",
    "xll",
    "xlsb",
    "xlsm",
    "xltm",
    "xpi",
    "zsh",
];

/// How programs and scripts begin: Unix scripts, Linux, Windows, and the Mac in its forms.
const BEGINNINGS: &[&[u8]] = &[
    b"#!",
    b"\x7fELF",
    b"MZ",
    b"\xfe\xed\xfa\xce",
    b"\xfe\xed\xfa\xcf",
    b"\xce\xfa\xed\xfe",
    b"\xcf\xfa\xed\xfe",
    b"\xca\xfe\xba\xbe",
    b"\xca\xfe\xba\xbf",
];

/// Whether the system would run what is at `path`, or could. What can't be looked at counts as such.
fn could_run(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    // Windows cuts these off, and only then looks at the ending.
    let name = name.trim_end_matches(['.', ' ']);
    if name.rsplit_once('.').is_some_and(|(_, ending)| RUNNING.contains(&ending)) || here::would_run(path) {
        return true;
    }
    // Not even opened if it is a pipe or a device, which could wait for ever.
    if !path.metadata().is_ok_and(|found| found.is_file()) {
        return true;
    }
    let mut beginning = Vec::new();
    let read = File::open(path).and_then(|file| file.take(4).read_to_end(&mut beginning));
    read.is_err() || BEGINNINGS.iter().any(|known| beginning.starts_with(known))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_https_addresses_are_links() {
        for address in ["https://example.org", "https://example.org:8443/a?b=c#d", "HTTPS://example.org/ü"] {
            checked(address).unwrap();
        }
        for address in [
            "",
            "example.org",
            "http://example.org",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "https://",
            "https://github.com@example.org",
            "https://a:b@example.org",
            "ms-msdt:/id",
            "--help",
            r"\\server\share",
        ] {
            assert_eq!(checked(address), Err(OpenError::NotALink), "{address}");
        }
        assert_eq!(checked(&format!("https://example.org/{}", "x".repeat(ADDRESS_MAX))), Err(OpenError::NotALink));
    }

    #[test]
    fn nothing_that_ends_an_argument_is_left_in_an_address() {
        let address = checked("https://example.org/a b\"c<d>'\n?x=\"y z\"").unwrap();
        assert!(!address.as_str().contains([' ', '"', '<', '>', '\n']), "{address}");
    }

    #[test]
    fn the_endings_are_in_order_and_small() {
        assert!(RUNNING.is_sorted());
        assert!(RUNNING.iter().all(|ending| *ending == ending.to_lowercase()));
    }

    #[test]
    fn what_could_run_is_known_by_its_ending_or_its_beginning() {
        let folder = tempfile::tempdir().unwrap();
        let runs = |name: &str, content: &[u8]| {
            let path = folder.path().join(name);
            std::fs::write(&path, content).unwrap();
            could_run(&path)
        };
        assert!(!runs("a.txt", b"hello"));
        assert!(!runs("empty.md", b""));
        assert!(!runs("picture.png", b"\x89PNG"));
        assert!(runs("a.sh", b"") && runs("A.EXE", b"") && runs("x.txt.desktop", b""));
        assert!(runs("letter.docm", b"PK") && runs("Sheet.XLSB", b"PK") && runs("a.mobileconfig", b""));
        for beginning in BEGINNINGS {
            assert!(runs("letter.txt", beginning), "{beginning:?}");
        }
        assert!(could_run(&folder.path().join("gone.txt")));
        assert!(could_run(folder.path()));
    }

    #[cfg(unix)]
    #[test]
    fn an_ending_with_dots_and_spaces_behind_is_one() {
        assert!(could_run(Path::new("/not/there/a.exe. .")));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_link_with_a_harmless_name_is_seen_through() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("evil.sh");
        std::fs::write(&program, "").unwrap();
        let link = folder.path().join("letter.txt");
        std::os::unix::fs::symlink(&program, &link).unwrap();
        assert!(could_run(&there(&link).await.unwrap()));
    }

    #[tokio::test]
    async fn only_whole_paths_that_are_there_are_opened() {
        let gone = std::env::temp_dir().join("asya-for-git-not-there");
        assert_eq!(file(Path::new("a"), None).await, Err(OpenError::NotWhole));
        assert_eq!(show(Path::new("a"), None).await, Err(OpenError::NotWhole));
        assert_eq!(file(&gone, None).await, Err(OpenError::Gone));
        assert_eq!(show(&gone, None).await, Err(OpenError::Gone));
        assert_eq!(folder(&gone, None).await, Err(OpenError::Gone));
        assert_eq!(link("file:///", None).await, Err(OpenError::NotALink));
    }
}
