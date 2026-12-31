//! Which of the programs that Windows says are installed are editors, and where their programs are.
//!
//! An entry is known by its name and its publisher, not by the number its installer gave it, which changes with version and processor.

use std::cmp::Reverse;

/// What an installer wrote of one program.
#[derive(Debug, Clone, Default)]
pub(crate) struct Installed {
    pub(crate) name: String,
    pub(crate) publisher: String,
    pub(crate) version: String,
    pub(crate) folder: String,
    /// The file with its icon, for most the program itself.
    pub(crate) icon: String,
    pub(crate) uninstaller: String,
}

enum Place {
    /// Below the folder it is installed in.
    Folder(&'static [&'static str]),
    /// Below the folder its uninstaller is in.
    Uninstaller(&'static [&'static str]),
    /// It is the file with the icon.
    Icon,
}

struct Known {
    name: &'static str,
    /// How the name in the registry begins; the version follows.
    begins: &'static [&'static str],
    publishers: &'static [&'static str],
    place: Place,
}

const JETBRAINS: &[&str] = &["JetBrains s.r.o."];

const EDITORS: &[Known] = &[
    Known {
        name: "Android Studio",
        begins: &["Android Studio"],
        publishers: &["Google LLC"],
        place: Place::Uninstaller(&[r"bin\studio64.exe", r"bin\studio.exe"]),
    },
    Known {
        name: "Aptana Studio",
        begins: &["Aptana Studio"],
        publishers: &["Appcelerator"],
        place: Place::Folder(&["AptanaStudio3.exe"]),
    },
    Known { name: "Brackets", begins: &["Brackets"], publishers: &["brackets.io"], place: Place::Folder(&["Brackets.exe"]) },
    Known { name: "CLion", begins: &["CLion"], publishers: JETBRAINS, place: Place::Folder(&[r"bin\clion64.exe", r"bin\clion.exe"]) },
    Known {
        name: "ColdFusion Builder",
        begins: &["Adobe ColdFusion Builder"],
        publishers: &["Adobe Systems Incorporated"],
        place: Place::Folder(&["CFBuilder.exe"]),
    },
    Known { name: "Cursor", begins: &["Cursor"], publishers: &["Cursor AI, Inc.", "Anysphere"], place: Place::Icon },
    Known {
        name: "DataSpell",
        begins: &["DataSpell"],
        publishers: JETBRAINS,
        place: Place::Folder(&[r"bin\dataspell64.exe", r"bin\dataspell.exe"]),
    },
    Known { name: "Fleet", begins: &["Fleet"], publishers: JETBRAINS, place: Place::Icon },
    Known { name: "GoLand", begins: &["GoLand"], publishers: JETBRAINS, place: Place::Folder(&[r"bin\goland64.exe", r"bin\goland.exe"]) },
    Known {
        name: "IntelliJ IDEA",
        begins: &["IntelliJ IDEA"],
        publishers: JETBRAINS,
        place: Place::Folder(&[r"bin\idea64.exe", r"bin\idea.exe"]),
    },
    Known {
        name: "IntelliJ IDEA Community Edition",
        begins: &["IntelliJ IDEA Community Edition"],
        publishers: JETBRAINS,
        place: Place::Folder(&[r"bin\idea64.exe", r"bin\idea.exe"]),
    },
    Known { name: "Notepad++", begins: &["Notepad++"], publishers: &["Notepad++ Team"], place: Place::Icon },
    Known {
        name: "PhpStorm",
        begins: &["PhpStorm"],
        publishers: JETBRAINS,
        place: Place::Folder(&[r"bin\phpstorm64.exe", r"bin\phpstorm.exe"]),
    },
    Known { name: "Pulsar", begins: &["Pulsar"], publishers: &["Pulsar-Edit"], place: Place::Icon },
    Known {
        name: "PyCharm",
        begins: &["PyCharm"],
        publishers: JETBRAINS,
        place: Place::Folder(&[r"bin\pycharm64.exe", r"bin\pycharm.exe"]),
    },
    Known {
        name: "PyCharm Community Edition",
        begins: &["PyCharm Community Edition"],
        publishers: JETBRAINS,
        place: Place::Folder(&[r"bin\pycharm64.exe", r"bin\pycharm.exe"]),
    },
    Known {
        name: "Rider",
        begins: &["JetBrains Rider", "Rider"],
        publishers: JETBRAINS,
        place: Place::Folder(&[r"bin\rider64.exe", r"bin\rider.exe"]),
    },
    Known { name: "RStudio", begins: &["RStudio"], publishers: &["RStudio", "Posit Software"], place: Place::Icon },
    Known {
        name: "RubyMine",
        begins: &["RubyMine"],
        publishers: JETBRAINS,
        place: Place::Folder(&[r"bin\rubymine64.exe", r"bin\rubymine.exe"]),
    },
    Known {
        name: "RustRover",
        begins: &["RustRover"],
        publishers: JETBRAINS,
        place: Place::Folder(&[r"bin\rustrover64.exe", r"bin\rustrover.exe"]),
    },
    Known { name: "SlickEdit", begins: &["SlickEdit"], publishers: &["SlickEdit Inc."], place: Place::Folder(&[r"win\vs.exe"]) },
    Known {
        name: "Sublime Text",
        begins: &["Sublime Text"],
        publishers: &["Sublime HQ Pty Ltd"],
        place: Place::Folder(&["subl.exe", "sublime_text.exe"]),
    },
    Known { name: "Typora", begins: &["Typora"], publishers: &["typora.io"], place: Place::Folder(&["typora.exe"]) },
    Known {
        name: "Visual Studio Code",
        begins: &["Microsoft Visual Studio Code"],
        publishers: &["Microsoft Corporation"],
        place: Place::Folder(&["Code.exe"]),
    },
    Known {
        name: "Visual Studio Code (Insiders)",
        begins: &["Microsoft Visual Studio Code Insiders"],
        publishers: &["Microsoft Corporation"],
        place: Place::Folder(&["Code - Insiders.exe"]),
    },
    Known {
        name: "VSCodium",
        begins: &["VSCodium"],
        publishers: &["VSCodium", "Microsoft Corporation"],
        place: Place::Folder(&["VSCodium.exe"]),
    },
    Known {
        name: "VSCodium (Insiders)",
        begins: &["VSCodium Insiders", "VSCodium (Insiders)", "VSCodium - Insiders"],
        publishers: &["VSCodium"],
        place: Place::Folder(&["VSCodium - Insiders.exe"]),
    },
    Known {
        name: "WebStorm",
        begins: &["WebStorm"],
        publishers: JETBRAINS,
        place: Place::Folder(&[r"bin\webstorm64.exe", r"bin\webstorm.exe"]),
    },
    Known { name: "Windsurf", begins: &["Windsurf"], publishers: &["Codeium", "Windsurf"], place: Place::Icon },
    Known { name: "Zed", begins: &["Zed"], publishers: &["Zed Industries"], place: Place::Icon },
];

/// The editors among `all`, each once and in its newest version, with its program. `exists` says whether a file is there.
pub(crate) fn choose(all: &[Installed], exists: impl Fn(&str) -> bool) -> Vec<(&'static str, String)> {
    let mut found: Vec<(&Known, &Installed)> = all.iter().filter_map(|one| Some((known(one)?, one))).collect();
    found.sort_by_key(|(_, one)| Reverse(numbers(&one.version)));
    let mut chosen: Vec<(&'static str, String)> = Vec::new();
    for (known, one) in found {
        if chosen.iter().any(|(name, _)| *name == known.name) {
            continue;
        }
        if let Some(program) = programs(known, one).into_iter().find(|program| exists(program)) {
            chosen.push((known.name, program));
        }
    }
    chosen
}

/// The editor whose beginning fits best: "PyCharm Community Edition 2025.1" begins as "PyCharm" does, too.
fn known(one: &Installed) -> Option<&'static Known> {
    let fits = |known: &Known| {
        let lengths = known.begins.iter().filter(|begins| one.name.starts_with(**begins)).map(|begins| begins.len());
        lengths.max().filter(|_| known.publishers.contains(&one.publisher.as_str()))
    };
    EDITORS.iter().filter_map(|known| Some((fits(known)?, known))).max_by_key(|(length, _)| *length).map(|(_, known)| known)
}

/// Where the program may be, the best first.
fn programs(known: &Known, one: &Installed) -> Vec<String> {
    let icon = icon(&one.icon);
    let below = |folder: &str, files: &[&str]| -> Vec<String> {
        let folder = folder.trim().trim_matches('"').trim_end_matches('\\');
        // Without a folder it would be looked for wherever we were started.
        if folder.is_empty() { Vec::new() } else { files.iter().map(|file| format!(r"{folder}\{file}")).collect() }
    };
    match known.place {
        Place::Icon => icon.into_iter().collect(),
        Place::Uninstaller(files) => {
            let uninstaller = one.uninstaller.trim().trim_matches('"');
            uninstaller.rsplit_once('\\').map(|(folder, _)| below(folder, files)).unwrap_or_default()
        }
        Place::Folder(files) => {
            let mut programs = below(&one.folder, files);
            // JetBrains' Toolbox names only the icon.
            programs.extend(icon.filter(|icon| {
                let name = |path: &str| path.rsplit('\\').next().unwrap_or_default().to_lowercase();
                files.iter().any(|file| name(file) == name(icon))
            }));
            programs
        }
    }
}

/// The program in `"C:\a\b.exe",0`.
fn icon(text: &str) -> Option<String> {
    let text = text.trim();
    let path = match text.strip_prefix('"') {
        Some(rest) => rest.split('"').next()?,
        None => match text.rsplit_once(',') {
            Some((path, number)) if number.trim().parse::<i32>().is_ok() => path,
            _ => text,
        },
    };
    path.to_lowercase().ends_with(".exe").then(|| path.to_owned())
}

fn numbers(version: &str) -> Vec<u64> {
    version.split(|c: char| !c.is_ascii_digit()).filter_map(|number| number.parse().ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn installed(name: &str, publisher: &str, version: &str, folder: &str, icon: &str) -> Installed {
        let own = str::to_owned;
        Installed {
            name: own(name),
            publisher: own(publisher),
            version: own(version),
            folder: own(folder),
            icon: own(icon),
            uninstaller: String::new(),
        }
    }

    #[test]
    fn editors_are_known_by_name_and_publisher() {
        let all = [
            installed("Microsoft Visual Studio Code (User)", "Microsoft Corporation", "1.99.0", r"C:\Code\", ""),
            installed("Microsoft Visual Studio Code Insiders (User)", "Microsoft Corporation", "1.100.0", r"C:\Insiders\", ""),
            installed("Cursor (User)", "Anysphere", "1.0", "", r"C:\Cursor\Cursor.exe"),
            installed("Cursor themes", "Somebody", "1.0", "", r"C:\themes.exe"),
            installed("Zed", "Zed Industries", "", "", "\"C:\\Zed\\Zed.exe\",0"),
        ];
        let found = choose(&all, |_| true);
        let mut names: Vec<_> = found.iter().map(|(name, path)| (*name, path.as_str())).collect();
        names.sort_unstable();
        assert_eq!(
            names,
            [
                ("Cursor", r"C:\Cursor\Cursor.exe"),
                ("Visual Studio Code", r"C:\Code\Code.exe"),
                ("Visual Studio Code (Insiders)", r"C:\Insiders\Code - Insiders.exe"),
                ("Zed", r"C:\Zed\Zed.exe"),
            ]
        );
    }

    #[test]
    fn the_newest_that_is_there_is_taken() {
        let one = |version: &str| installed(&format!("PyCharm {version}"), "JetBrains s.r.o.", version, &format!(r"C:\{version}"), "");
        let all = [one("2024.10.1"), one("2025.1"), one("2024.9")];
        assert_eq!(choose(&all, |_| true), [("PyCharm", r"C:\2025.1\bin\pycharm64.exe".to_owned())]);
        let found = choose(&all, |path| !path.contains("2025"));
        assert_eq!(found, [("PyCharm", r"C:\2024.10.1\bin\pycharm64.exe".to_owned())]);
        assert_eq!(choose(&all, |_| false), []);
    }

    #[test]
    fn two_editions_are_two_editors() {
        let one = |name: &str| installed(name, "JetBrains s.r.o.", "2025.1", r"C:\x", "");
        let found = choose(&[one("PyCharm 2025.1"), one("PyCharm Community Edition 2025.1")], |_| true);
        assert_eq!(found.iter().map(|(name, _)| *name).collect::<Vec<_>>(), ["PyCharm", "PyCharm Community Edition"]);
    }

    #[test]
    fn a_program_of_the_toolbox_is_found_by_its_icon() {
        let own = installed("RustRover 2025.1", "JetBrains s.r.o.", "2025.1", "", r"C:\T\bin\RustRover64.exe,0");
        assert_eq!(choose(&[own], |_| true), [("RustRover", r"C:\T\bin\RustRover64.exe".to_owned())]);
        let other = installed("RustRover 2025.1", "JetBrains s.r.o.", "2025.1", "", r"C:\T\uninstall.exe");
        assert_eq!(choose(&[other], |_| true), []);
    }

    #[test]
    fn beside_the_uninstaller() {
        let mut own = installed("Android Studio", "Google LLC", "1", "", "");
        own.uninstaller = "\"C:\\Program Files\\Android\\uninstall.exe\"".to_owned();
        assert_eq!(choose(&[own], |_| true), [("Android Studio", r"C:\Program Files\Android\bin\studio64.exe".to_owned())]);
    }

    #[test]
    fn icons_are_read_in_every_form() {
        assert_eq!(icon(r"C:\a, b\c.exe").as_deref(), Some(r"C:\a, b\c.exe"));
        assert_eq!(icon(r"C:\a, b\c.exe,-3").as_deref(), Some(r"C:\a, b\c.exe"));
        assert_eq!(icon("\"C:\\a, b\\c.EXE\",0").as_deref(), Some(r"C:\a, b\c.EXE"));
        assert_eq!(icon(r"C:\a.ico"), None);
        assert_eq!(icon(""), None);
    }
}
