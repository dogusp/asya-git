//! Programs on Windows, and what the registry knows of those that are installed.

use std::{
    os::windows::process::CommandExt as _,
    path::{Path, PathBuf},
    process::Command,
};

use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE};

use super::{Start, StartError, as_the_user_has_it, changed, detach};
use crate::editors::Installed;

// `winbase.h`, "Process Creation Flags".
const DETACHED_PROCESS: u32 = 0x0000_0008;
const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

const UNINSTALL: [&str; 2] =
    [r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall", r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall"];

/// The variable with the user's own folder.
pub(super) const HOME: &str = "USERPROFILE";

pub(super) fn check(program: &Path) -> Result<(), StartError> {
    let shown = || program.display().to_string();
    // Windows gives everything else that it runs to a shell.
    if !program.extension().is_some_and(|ending| ending.eq_ignore_ascii_case("exe") || ending.eq_ignore_ascii_case("com")) {
        return Err(StartError::NotAProgram(shown()));
    }
    // The links of programs from the Store lead to nothing that can be looked at.
    if program.symlink_metadata().is_ok() { Ok(()) } else { Err(StartError::NoProgram(shown())) }
}

pub(super) async fn run(start: Start) -> Result<(), StartError> {
    let mut command = Command::new(&start.program);
    as_the_user_has_it(&mut command, changed());
    command.args(&start.arguments).envs(start.environment.iter().map(|(name, value)| (name, value)));
    if let Some(folder) = &start.folder {
        command.current_dir(plain(folder));
    }
    if start.needs_console {
        return in_a_console(&mut command).await;
    }
    command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    detach(&mut command).await
}

/// A program for a console has its input and output there, so they are left alone.
async fn in_a_console(command: &mut Command) -> Result<(), StartError> {
    command.creation_flags(CREATE_NEW_CONSOLE | CREATE_NEW_PROCESS_GROUP);
    let child = command.spawn().map_err(|error| StartError::Other(error.to_string()))?;
    super::settle(child).await
}

/// `path` without `\\?\`, which many programs don't take, unless it needs it.
pub(crate) fn plain(path: &Path) -> PathBuf {
    let Some(text) = path.to_str() else { return path.to_owned() };
    match text.strip_prefix(r"\\?\") {
        Some(share) if share.get(..4).is_some_and(|start| start.eq_ignore_ascii_case(r"UNC\")) => {
            PathBuf::from(format!(r"\\{}", &share[4..]))
        }
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => path.to_owned(),
    }
}

/// The text `name` of the key at `path`; `""` is the key's own.
pub(crate) fn registry_text(root: &Key, path: &str, name: &str) -> Option<String> {
    root.open(path).ok()?.get_string(name).ok().filter(|text| !text.is_empty())
}

/// A path as the registry writes it, with the only variable that stands in them.
pub(crate) fn registry_path(text: &str) -> PathBuf {
    let text = text.trim().trim_matches('"');
    match (text.get(..12), std::env::var_os("SystemRoot")) {
        (Some(start), Some(root)) if start.eq_ignore_ascii_case("%SystemRoot%") => {
            PathBuf::from(root).join(text[12..].trim_start_matches('\\'))
        }
        _ => PathBuf::from(text),
    }
}

/// All that is installed for this user or for everybody.
pub(crate) fn installed() -> Vec<Installed> {
    let mut found = Vec::new();
    for root in [CURRENT_USER, LOCAL_MACHINE] {
        for path in UNINSTALL {
            let Ok(all) = root.open(path) else { continue };
            let Ok(names) = all.keys() else { continue };
            for name in names {
                let Ok(one) = all.open(&name) else { continue };
                let text = |name: &str| one.get_string(name).unwrap_or_default();
                found.push(Installed {
                    name: text("DisplayName"),
                    publisher: text("Publisher"),
                    version: text("DisplayVersion"),
                    folder: text("InstallLocation"),
                    icon: text("DisplayIcon"),
                    uninstaller: text("UninstallString"),
                });
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_program_itself_is_started() {
        assert!(matches!(check(Path::new(r"C:\code.cmd")), Err(StartError::NotAProgram(_))));
        assert!(matches!(check(Path::new(r"C:\code")), Err(StartError::NotAProgram(_))));
        assert!(matches!(check(Path::new(r"C:\not there.exe")), Err(StartError::NoProgram(_))));
        check(&std::env::current_exe().unwrap()).unwrap();
    }

    #[test]
    fn paths_of_the_registry_are_read() {
        assert_eq!(registry_path("\"C:\\a b\\c.exe\""), Path::new(r"C:\a b\c.exe"));
        let root = std::env::var_os("SystemRoot").unwrap();
        assert_eq!(registry_path(r"%systemroot%\System32\x.exe"), Path::new(&root).join(r"System32\x.exe"));
        assert_eq!(registry_path("ü"), Path::new("ü"));
    }

    #[test]
    fn long_forms_become_plain_ones() {
        for (long, short) in
            [(r"\\?\C:\a b", r"C:\a b"), (r"\\?\UNC\s\share\x", r"\\s\share\x"), (r"C:\a", r"C:\a"), (r"\\?\Volume{1}\", r"\\?\Volume{1}\")]
        {
            assert_eq!(plain(Path::new(long)), Path::new(short));
        }
    }

    #[test]
    fn the_registry_answers() {
        assert_eq!(registry_text(LOCAL_MACHINE, r"SOFTWARE\Asya\Not there", "x"), None);
        let system = registry_text(LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "SystemRoot");
        assert!(system.is_some());
        let _ = installed();
    }
}
