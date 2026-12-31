//! Terminals on a Mac, known by the identifiers of their apps. Most open a folder they are given; the others are told by their own program.

use super::{How, Terminal};
use crate::programs::{PLACEHOLDER, here::app};

struct Entry {
    name: &'static str,
    identifiers: &'static [&'static str],
    /// The program inside of the app that takes arguments; `None`: the app takes the folder.
    program: Option<&'static str>,
    how: How,
}

const fn opens(name: &'static str, identifiers: &'static [&'static str]) -> Entry {
    Entry { name, identifiers, program: None, how: How::with(&[PLACEHOLDER]) }
}

const fn told(name: &'static str, identifiers: &'static [&'static str], program: &'static str, how: How) -> Entry {
    Entry { name, identifiers, program: Some(program), how }
}

const TERMINALS: &[Entry] = &[
    told("Alacritty", &["org.alacritty", "io.alacritty"], "Contents/MacOS/alacritty", How::with(&["--working-directory", PLACEHOLDER])),
    opens("Ghostty", &["com.mitchellh.ghostty"]),
    opens("Hyper", &["co.zeit.hyper"]),
    opens("iTerm2", &["com.googlecode.iterm2"]),
    told("kitty", &["net.kovidgoyal.kitty"], "Contents/MacOS/kitty", How::with(&["--single-instance", "--directory", PLACEHOLDER])),
    opens("PowerShell", &["com.microsoft.powershell"]),
    told("Tabby", &["org.tabby"], "Contents/MacOS/Tabby", How::with(&["open", PLACEHOLDER])),
    opens("Terminal", &["com.apple.Terminal"]),
    opens("Warp", &["dev.warp.Warp-Stable"]),
    told("WezTerm", &["com.github.wez.wezterm"], "Contents/MacOS/wezterm", How::with(&["start", "--cwd", PLACEHOLDER])),
];

pub(super) fn find() -> Vec<Terminal> {
    let found = TERMINALS.iter().filter_map(|entry| {
        let app = entry.identifiers.iter().find_map(|identifier| app(identifier))?;
        let path = match entry.program {
            Some(program) => Some(app.join(program)).filter(|program| program.is_file())?,
            None => app,
        };
        Some(Terminal { name: entry.name.to_owned(), path, how: entry.how })
    });
    found.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_macs_own_is_always_there() {
        assert!(find().iter().any(|terminal| terminal.name == "Terminal"));
    }
}
