//! Programs on Linux. In Flatpak the user's editors and terminals are outside of the sandbox, and `flatpak-spawn --host` starts them there; the
//! manifest has to allow it (`--talk-name=org.freedesktop.Flatpak`).

use std::{
    collections::HashSet,
    ffi::{OsStr, OsString},
    os::unix::{
        ffi::{OsStrExt as _, OsStringExt as _},
        fs::PermissionsExt as _,
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use super::{Changed, Start, StartError, as_the_user_has_it, changed, detach};
use crate::linux::is_flatpak;

/// Flatpak's own program for this, in every sandbox.
const TO_THE_HOST: &str = "/usr/bin/flatpak-spawn";

/// What an AppImage sets for itself, and what only it can use.
const APPIMAGE_OWN: [&str; 4] = ["APPDIR", "APPIMAGE", "ARGV0", "OWD"];

/// Folders of programs that every desktop looks in, whatever this program was given.
const USUAL_FOLDERS: [&str; 4] = ["/usr/local/bin", "/usr/bin", "/bin", "/snap/bin"];

/// The variable with the user's own folder.
pub(super) const HOME: &str = "HOME";

pub(super) fn check(program: &Path) -> Result<(), StartError> {
    // Out of the sandbox it can't be seen; starting it says whether it is there.
    if is_flatpak() || is_program(program) { Ok(()) } else { Err(StartError::NoProgram(program.display().to_string())) }
}

pub(super) async fn run(start: Start) -> Result<(), StartError> {
    let mut command = if is_flatpak() { on_the_host(&start) } else { here(&start, changed(), std::env::var_os("APPDIR").as_deref()) };
    detach(&mut command).await
}

/// The program gets the environment of the host, where nothing of ours is.
fn on_the_host(start: &Start) -> Command {
    let mut command = Command::new(TO_THE_HOST);
    command.arg("--host");
    if let Some(folder) = &start.folder {
        command.arg(joined("--directory=", folder.as_os_str()));
    }
    for (name, value) in &start.environment {
        command.arg(format!("--env={name}={value}"));
    }
    command.arg(&start.program).args(&start.arguments);
    command
}

fn here(start: &Start, changed: &Changed, image: Option<&OsStr>) -> Command {
    let mut command = Command::new(&start.program);
    as_the_user_has_it(&mut command, changed);
    command.args(&start.arguments).envs(start.environment.iter().map(|(name, value)| (name, value)));
    if let Some(folder) = &start.folder {
        command.current_dir(folder);
    }
    if let Some(image) = image.filter(|image| image.len() > 1) {
        for name in APPIMAGE_OWN {
            command.env_remove(name);
        }
        // The image's own start set some of them before we changed them, so these are looked at as they were.
        let ours = std::env::vars_os().filter(|(name, _)| !changed.iter().any(|(other, _)| other == name));
        let theirs = changed.iter().filter_map(|(name, value)| Some((name.clone(), value.clone()?)));
        for (name, value) in ours.chain(theirs) {
            match without(&value, image) {
                None => {}
                Some(rest) if rest.is_empty() => {
                    command.env_remove(name);
                }
                Some(rest) => {
                    command.env(name, rest);
                }
            }
        }
    }
    command
}

/// `value`, a list with `:`, without what is inside of the AppImage: another program would take our libraries for its own. `None` when nothing of
/// it is.
fn without(value: &OsStr, image: &OsStr) -> Option<OsString> {
    let is_ours = |entry: &&[u8]| Path::new(OsStr::from_bytes(entry)).starts_with(image);
    let entries: Vec<&[u8]> = value.as_bytes().split(|&byte| byte == b':').collect();
    if !entries.iter().any(is_ours) {
        return None;
    }
    let rest: Vec<&[u8]> = entries.into_iter().filter(|entry| !is_ours(entry) && !entry.is_empty()).collect();
    Some(OsString::from_vec(rest.join(&b':')))
}

fn joined(option: &str, value: &OsStr) -> OsString {
    let mut joined = OsString::from(option);
    joined.push(value);
    joined
}

fn is_program(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|found| found.is_file() && found.permissions().mode() & 0o111 != 0)
}

/// The folders where programs are, in the order they are looked through.
fn folders(home: &Path) -> Vec<PathBuf> {
    // The sandbox's own list says nothing of the host.
    let listed = std::env::var_os("PATH").filter(|_| !is_flatpak()).unwrap_or_default();
    let usual = USUAL_FOLDERS.map(PathBuf::from).into_iter().chain([home.join(".local/bin")]);
    let mut folders: Vec<PathBuf> = Vec::new();
    for folder in std::env::split_paths(&listed).chain(usual) {
        if folder.is_absolute() && !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    folders
}

/// Those of `candidates` that are programs. **This blocks.**
fn existing(candidates: &[PathBuf]) -> HashSet<PathBuf> {
    if !is_flatpak() {
        return candidates.iter().filter(|path| is_program(path)).cloned().collect();
    }
    let mut find = Command::new(TO_THE_HOST);
    find.args(["--host", "find", "-L"]).args(candidates);
    find.args(["-maxdepth", "0", "-type", "f", "-perm", "-100", "-print0"]);
    // It says with its code that some are not there, which is no failure.
    match find.stdin(Stdio::null()).stderr(Stdio::null()).output() {
        Ok(found) => listed(&found.stdout),
        Err(error) => {
            tracing::info!(%error, "the programs outside of the sandbox can't be looked for");
            HashSet::new()
        }
    }
}

/// A program that can be found.
pub(crate) struct Known {
    pub(crate) name: &'static str,
    /// What it is called in the folders of programs, the first that is there counts.
    pub(crate) commands: &'static [&'static str],
    /// Whole paths; `~/` is the home folder.
    pub(crate) elsewhere: &'static [&'static str],
    /// Its names on Flathub. Flatpak makes a program with that name for each that is installed.
    pub(crate) flatpaks: &'static [&'static str],
}

impl AsRef<Known> for Known {
    fn as_ref(&self) -> &Self {
        self
    }
}

/// Those of `all` that are there, with their programs. **This blocks.**
pub(crate) fn look_for<K: AsRef<Known>>(all: &'static [K]) -> Vec<(&'static K, PathBuf)> {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from).filter(|home| home.is_absolute()) else {
        return Vec::new();
    };
    let folders = folders(&home);
    let places: Vec<_> = all.iter().map(|one| (one, places(one.as_ref(), &folders, &home))).collect();
    let candidates: Vec<PathBuf> = places.iter().flat_map(|(_, places)| places.iter().cloned()).collect();
    let there = existing(&candidates);
    places.into_iter().filter_map(|(one, places)| Some((one, places.into_iter().find(|place| there.contains(place))?))).collect()
}

/// The program that is called `command`. **This blocks.**
pub(crate) fn command(command: &str) -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    folders(&home).into_iter().map(|folder| folder.join(command)).find(|path| is_program(path))
}

/// Where `known` may be, the best first.
fn places(known: &Known, folders: &[PathBuf], home: &Path) -> Vec<PathBuf> {
    let commands = known.commands.iter().flat_map(|command| folders.iter().map(move |folder| folder.join(command)));
    let elsewhere = known.elsewhere.iter().map(|path| match path.strip_prefix("~/") {
        Some(below) => home.join(below),
        None => PathBuf::from(path),
    });
    let exports = [PathBuf::from("/var/lib/flatpak/exports/bin"), home.join(".local/share/flatpak/exports/bin")];
    let flatpaks = known.flatpaks.iter().flat_map(|name| exports.iter().map(move |folder| folder.join(name)));
    commands.chain(elsewhere).chain(flatpaks).collect()
}

fn listed(answer: &[u8]) -> HashSet<PathBuf> {
    answer.split(|&byte| byte == 0).filter(|path| !path.is_empty()).map(|path| PathBuf::from(OsStr::from_bytes(path))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(command: &Command) -> Vec<&OsStr> {
        std::iter::once(command.get_program()).chain(command.get_args()).collect()
    }

    #[test]
    fn out_of_the_sandbox_every_argument_stays_its_own() {
        let mut start = Start::new(Path::new("/usr/bin/code"), ["-n".into(), "/a b;c".into()]);
        start.folder = Some("/a b".into());
        start.environment = vec![("X", "1".to_owned())];
        assert_eq!(
            words(&on_the_host(&start)),
            ["/usr/bin/flatpak-spawn", "--host", "--directory=/a b", "--env=X=1", "/usr/bin/code", "-n", "/a b;c"]
        );
    }

    #[test]
    fn a_program_gets_the_users_environment_without_the_appimage() {
        let mut start = Start::new(Path::new("/usr/bin/code"), []);
        start.environment = vec![("X", "1".to_owned())];
        let changed = [
            ("QT_PLUGIN_PATH".into(), Some("/tmp/.mount_a/plugins:/theirs".into())),
            ("QML_IMPORT_PATH".into(), Some("/tmp/.mount_a/qml".into())),
            ("QV4_GC_TIMELIMIT".into(), None),
        ];
        let value = |image: Option<&str>, name: &str| {
            let command = here(&start, &changed, image.map(OsStr::new));
            let found = command.get_envs().find(|(known, _)| *known == name).map(|(_, value)| value.map(OsStr::to_owned));
            found
        };
        assert_eq!(value(None, "QT_PLUGIN_PATH"), Some(Some("/tmp/.mount_a/plugins:/theirs".into())));
        assert_eq!(value(Some("/tmp/.mount_a"), "QT_PLUGIN_PATH"), Some(Some("/theirs".into())));
        assert_eq!(value(Some("/tmp/.mount_a"), "QML_IMPORT_PATH"), Some(None));
        assert_eq!(value(None, "QV4_GC_TIMELIMIT"), Some(None));
        assert_eq!(value(None, "X"), Some(Some("1".into())));
    }

    #[test]
    fn nothing_of_the_appimage_reaches_another_program() {
        let image = OsStr::new("/tmp/.mount_a");
        let left = |value: &str| without(OsStr::new(value), image).map(|rest| rest.into_string().unwrap());
        assert_eq!(left("/usr/lib:/lib"), None);
        assert_eq!(left("/tmp/.mount_a/usr/lib"), Some(String::new()));
        assert_eq!(left("/tmp/.mount_a/usr/lib:/opt/lib:"), Some("/opt/lib".to_owned()));
        assert_eq!(left("/tmp/.mount_ab/lib"), None);
    }

    #[test]
    fn only_files_that_can_run_are_programs() {
        let folder = tempfile::tempdir().unwrap();
        let [program, text, inner] = ["p", "t", "d"].map(|name| folder.path().join(name));
        std::fs::write(&program, "").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(&text, "").unwrap();
        std::fs::create_dir(&inner).unwrap();
        let found = existing(&[program.clone(), text, inner, folder.path().join("none")]);
        assert_eq!(found, HashSet::from([program]));
    }

    #[test]
    fn a_program_is_looked_for_in_order() {
        let known = Known { name: "X", commands: &["x", "x-editor"], elsewhere: &["~/tools/x", "/opt/x"], flatpaks: &["org.x.X"] };
        let places = places(&known, &["/a".into(), "/b".into()], Path::new("/home/ann"));
        let expected = [
            "/a/x",
            "/b/x",
            "/a/x-editor",
            "/b/x-editor",
            "/home/ann/tools/x",
            "/opt/x",
            "/var/lib/flatpak/exports/bin/org.x.X",
            "/home/ann/.local/share/flatpak/exports/bin/org.x.X",
        ];
        assert_eq!(places, expected.map(PathBuf::from));
    }

    #[test]
    fn the_hosts_answer_is_read() {
        assert_eq!(listed(b"/usr/bin/a\0/x\ny\0"), HashSet::from(["/usr/bin/a".into(), "/x\ny".into()]));
        assert!(listed(b"").is_empty());
    }

    #[test]
    fn the_folders_of_programs_are_whole_and_each_there_once() {
        let folders = folders(Path::new("/home/ann"));
        assert!(folders.contains(&"/home/ann/.local/bin".into()) && folders.iter().all(|folder| folder.is_absolute()));
        assert_eq!(folders.iter().collect::<HashSet<_>>().len(), folders.len());
    }
}
