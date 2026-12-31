//! Terminals on Windows. Each says in a place of its own in the registry where it is.

use std::path::PathBuf;

use windows_registry::{CLASSES_ROOT, CURRENT_USER, LOCAL_MACHINE};

use super::{How, Terminal};
use crate::programs::{
    PLACEHOLDER,
    here::{registry_path, registry_text},
};

/// A program for a console.
const fn console(arguments: &'static [&'static str]) -> How {
    How { arguments, environment: &[], needs_console: true }
}

pub(super) fn find() -> Vec<Terminal> {
    let found: [(&str, Option<PathBuf>, How); 12] = [
        ("Alacritty", alacritty(), How::with(&["--working-directory", PLACEHOLDER])),
        ("Command Prompt", system("cmd.exe"), console(&[])),
        (
            "Cygwin",
            cygwin(),
            // With this variable Cygwin's login shell stays in the folder.
            How { arguments: &["--dir", PLACEHOLDER, "-"], environment: &[("CHERE_INVOKING", "1")], needs_console: false },
        ),
        ("Fluent Terminal", from_the_store("flute.exe"), How::with(&["new"])),
        ("Git Bash", git_bash(), How::with(&["--cd=%TARGET_PATH%"])),
        ("Hyper", hyper(), How::with(&[PLACEHOLDER])),
        ("PowerShell", app_path("pwsh.exe").or_else(|| from_the_store("pwsh.exe")), console(&["-WorkingDirectory", PLACEHOLDER])),
        ("Warp", warp(), How::with(&["warp://action/new_tab?path=%TARGET_ADDRESS%"])),
        ("Windows PowerShell", app_path("PowerShell.exe").or_else(|| system(r"WindowsPowerShell\v1.0\powershell.exe")), console(&[])),
        // Its `;` parts commands, so the folder's name is not among the arguments.
        ("Windows Terminal", from_the_store("wt.exe"), How::with(&["-d", "."])),
        ("WSL", wsl(), console(&["--cd", PLACEHOLDER])),
        ("WezTerm", program_files(r"WezTerm\wezterm-gui.exe"), How::with(&["start", "--cwd", PLACEHOLDER])),
    ];
    found.into_iter().filter_map(|(name, path, how)| Some(Terminal { name: name.to_owned(), path: path?, how })).collect()
}

fn variable(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from).filter(|path| path.is_absolute())
}

fn there(path: PathBuf) -> Option<PathBuf> {
    // The Store's links can't be followed, but are there.
    (path.is_absolute() && path.symlink_metadata().is_ok()).then_some(path)
}

fn system(program: &str) -> Option<PathBuf> {
    there(variable("SystemRoot")?.join("System32").join(program))
}

fn from_the_store(program: &str) -> Option<PathBuf> {
    there(variable("LOCALAPPDATA")?.join(r"Microsoft\WindowsApps").join(program))
}

fn program_files(program: &str) -> Option<PathBuf> {
    there(variable("ProgramFiles")?.join(program))
}

fn app_path(program: &str) -> Option<PathBuf> {
    let key = format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\{program}");
    [CURRENT_USER, LOCAL_MACHINE].into_iter().find_map(|root| there(registry_path(&registry_text(root, &key, "")?)))
}

fn git_bash() -> Option<PathBuf> {
    let root = [CURRENT_USER, LOCAL_MACHINE].into_iter().find_map(|root| registry_text(root, r"SOFTWARE\GitForWindows", "InstallPath"))?;
    there(registry_path(&root).join("git-bash.exe"))
}

fn cygwin() -> Option<PathBuf> {
    [r"SOFTWARE\Cygwin\setup", r"SOFTWARE\WOW6432Node\Cygwin\setup"]
        .into_iter()
        .find_map(|key| there(registry_path(&registry_text(LOCAL_MACHINE, key, "rootdir")?).join(r"bin\mintty.exe")))
}

fn hyper() -> Option<PathBuf> {
    let command = registry_text(CURRENT_USER, r"Software\Classes\Directory\Background\shell\Hyper\command", "")?;
    // `"C:\…\Hyper.exe" "%V"`
    let named = command.strip_prefix('"').and_then(|rest| rest.split('"').next()).and_then(|path| there(path.into()));
    named.or_else(|| there(variable("LOCALAPPDATA")?.join(r"hyper\Hyper.exe")))
}

fn warp() -> Option<PathBuf> {
    let named = registry_text(CURRENT_USER, r"Software\Warp.dev\Warp", "InstallationPath").and_then(|path| there(registry_path(&path)));
    // Older ones name only the folder.
    named
        .filter(|path| path.is_file())
        .or_else(|| there(variable("LOCALAPPDATA")?.join(r"Programs\Warp\warp.exe")))
        .or_else(|| there(variable("LOCALAPPDATA")?.join(r"warp\Warp\warp.exe")))
        .or_else(|| program_files(r"Warp\warp.exe"))
}

fn alacritty() -> Option<PathBuf> {
    let icon = registry_text(CLASSES_ROOT, r"Directory\Background\shell\Open Alacritty here", "Icon");
    icon.and_then(|path| there(registry_path(&path))).or_else(|| program_files(r"Alacritty\alacritty.exe"))
}

/// `wsl.exe` is there on every Windows; a Linux in it only when one was installed.
fn wsl() -> Option<PathBuf> {
    registry_text(CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Lxss", "DefaultDistribution")?;
    system("wsl.exe")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_own_are_always_there() {
        let found = find();
        for name in ["Command Prompt", "Windows PowerShell"] {
            assert!(found.iter().any(|terminal| terminal.name == name), "{name}");
        }
    }
}
