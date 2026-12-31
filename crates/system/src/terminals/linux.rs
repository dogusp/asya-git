//! Terminals on Linux, known by the names of their programs.

use super::{How, Terminal};
use crate::programs::{
    PLACEHOLDER,
    here::{Known, look_for},
};

struct Entry {
    known: Known,
    how: How,
}

impl AsRef<Known> for Entry {
    fn as_ref(&self) -> &Known {
        &self.known
    }
}

const fn entry(name: &'static str, commands: &'static [&'static str], flatpaks: &'static [&'static str], how: How) -> Entry {
    Entry { known: Known { name, commands, elsewhere: &[], flatpaks }, how }
}

const SPLIT: How = How::with(&["--working-directory", PLACEHOLDER]);
const JOINED: How = How::with(&["--working-directory=%TARGET_PATH%"]);
/// It begins in the folder it is started in.
const PLAIN: How = How::with(&[]);

const TERMINALS: &[Entry] = &[
    entry("Alacritty", &["alacritty"], &["org.alacritty.Alacritty"], SPLIT),
    entry("Deepin Terminal", &["deepin-terminal"], &[], How::with(&["-w", PLACEHOLDER])),
    entry("elementary Terminal", &["io.elementary.terminal"], &[], How::with(&["-w", PLACEHOLDER])),
    entry("foot", &["foot"], &[], JOINED),
    entry("Ghostty", &["ghostty"], &[], JOINED),
    entry("GNOME Console", &["kgx"], &["org.gnome.Console"], SPLIT),
    entry("GNOME Terminal", &["gnome-terminal"], &[], SPLIT),
    entry("kitty", &["kitty"], &[], How::with(&["--single-instance", "--directory", PLACEHOLDER])),
    entry("Konsole", &["konsole"], &["org.kde.konsole"], How::with(&["--workdir", PLACEHOLDER])),
    entry("LXTerminal", &["lxterminal"], &[], JOINED),
    entry("MATE Terminal", &["mate-terminal"], &[], SPLIT),
    entry("Ptyxis", &["ptyxis"], &["app.devsuite.Ptyxis"], How::with(&["--new-window", "--working-directory", PLACEHOLDER])),
    entry("rxvt-unicode", &["urxvt"], &[], How::with(&["-cd", PLACEHOLDER])),
    entry("Terminator", &["terminator"], &[], SPLIT),
    entry("Terminology", &["terminology"], &[], How::with(&["-d", PLACEHOLDER])),
    entry("Tilix", &["tilix"], &["com.gexperts.Tilix"], SPLIT),
    entry("Warp", &["warp-terminal"], &[], PLAIN),
    entry("WezTerm", &["wezterm"], &["org.wezfurlong.wezterm"], How::with(&["start", "--cwd", PLACEHOLDER])),
    entry("Xfce Terminal", &["xfce4-terminal"], &[], SPLIT),
    entry("XTerm", &["xterm"], &[], PLAIN),
];

pub(super) fn find() -> Vec<Terminal> {
    let found = look_for(TERMINALS).into_iter();
    found.map(|(entry, path)| Terminal { name: entry.known.name.to_owned(), path, how: entry.how }).collect()
}
