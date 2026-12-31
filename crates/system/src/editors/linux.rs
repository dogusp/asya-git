//! Editors on Linux, known by the names of their programs.

use super::Editor;
use crate::programs::here::{Known, look_for};

const EDITORS: &[Known] = &[
    Known {
        name: "Android Studio",
        commands: &["studio", "android-studio"],
        elsewhere: &["~/.local/share/JetBrains/Toolbox/scripts/studio"],
        flatpaks: &["com.google.AndroidStudio"],
    },
    Known { name: "Atom", commands: &["atom"], elsewhere: &[], flatpaks: &[] },
    Known {
        name: "CLion",
        commands: &["clion"],
        elsewhere: &["~/.local/share/JetBrains/Toolbox/scripts/clion", "~/.local/share/JetBrains/Toolbox/scripts/clion1"],
        flatpaks: &["com.jetbrains.CLion"],
    },
    Known { name: "Cursor", commands: &["cursor"], elsewhere: &[], flatpaks: &[] },
    Known { name: "elementary Code", commands: &["io.elementary.code"], elsewhere: &[], flatpaks: &["io.elementary.code"] },
    Known { name: "Emacs", commands: &["emacs"], elsewhere: &[], flatpaks: &["org.gnu.emacs"] },
    Known { name: "gedit", commands: &["gedit"], elsewhere: &[], flatpaks: &["org.gnome.gedit"] },
    Known { name: "GNOME Builder", commands: &["gnome-builder"], elsewhere: &[], flatpaks: &["org.gnome.Builder"] },
    Known { name: "GNOME Text Editor", commands: &["gnome-text-editor"], elsewhere: &[], flatpaks: &["org.gnome.TextEditor"] },
    Known {
        name: "GoLand",
        commands: &["goland"],
        elsewhere: &["~/.local/share/JetBrains/Toolbox/scripts/goland"],
        flatpaks: &["com.jetbrains.GoLand"],
    },
    Known { name: "gVim", commands: &["gvim"], elsewhere: &[], flatpaks: &[] },
    Known {
        name: "IntelliJ IDEA",
        commands: &["idea", "intellij-idea-ultimate", "intellij-idea-community"],
        elsewhere: &["~/.local/share/JetBrains/Toolbox/scripts/idea", "~/.local/share/JetBrains/Toolbox/scripts/intellij-idea-ultimate"],
        flatpaks: &["com.jetbrains.IntelliJ-IDEA-Ultimate", "com.jetbrains.IntelliJ-IDEA-Community"],
    },
    Known { name: "Kate", commands: &["kate"], elsewhere: &[], flatpaks: &["org.kde.kate"] },
    Known { name: "Lite XL", commands: &["lite-xl"], elsewhere: &[], flatpaks: &["com.lite_xl.LiteXL"] },
    Known { name: "Mousepad", commands: &["mousepad"], elsewhere: &[], flatpaks: &["org.xfce.mousepad"] },
    Known { name: "Neovide", commands: &["neovide"], elsewhere: &[], flatpaks: &["dev.neovide.neovide"] },
    Known { name: "Neovim-Qt", commands: &["nvim-qt"], elsewhere: &[], flatpaks: &[] },
    Known { name: "Notepadqq", commands: &["notepadqq"], elsewhere: &[], flatpaks: &["com.notepadqq.Notepadqq"] },
    Known {
        name: "PhpStorm",
        commands: &["phpstorm"],
        elsewhere: &["~/.local/share/JetBrains/Toolbox/scripts/phpstorm", "~/.local/share/JetBrains/Toolbox/scripts/PhpStorm"],
        flatpaks: &["com.jetbrains.PhpStorm"],
    },
    Known { name: "Pluma", commands: &["pluma"], elsewhere: &[], flatpaks: &[] },
    Known { name: "Pulsar", commands: &["pulsar"], elsewhere: &[], flatpaks: &["dev.pulsar_edit.Pulsar"] },
    Known {
        name: "PyCharm",
        commands: &["pycharm", "pycharm-professional", "pycharm-community"],
        elsewhere: &["~/.local/share/JetBrains/Toolbox/scripts/pycharm"],
        flatpaks: &["com.jetbrains.PyCharm-Professional", "com.jetbrains.PyCharm-Community"],
    },
    Known {
        name: "Rider",
        commands: &["rider"],
        elsewhere: &["~/.local/share/JetBrains/Toolbox/scripts/rider"],
        flatpaks: &["com.jetbrains.Rider"],
    },
    Known {
        name: "RubyMine",
        commands: &["rubymine"],
        elsewhere: &["~/.local/share/JetBrains/Toolbox/scripts/rubymine"],
        flatpaks: &["com.jetbrains.RubyMine"],
    },
    Known {
        name: "RustRover",
        commands: &["rustrover"],
        elsewhere: &["~/.local/share/JetBrains/Toolbox/scripts/rustrover"],
        flatpaks: &["com.jetbrains.RustRover"],
    },
    Known {
        name: "SlickEdit",
        commands: &[],
        elsewhere: &[
            "/opt/slickedit-pro2018/bin/vs",
            "/opt/slickedit-pro2017/bin/vs",
            "/opt/slickedit-pro2016/bin/vs",
            "/opt/slickedit-pro2015/bin/vs",
        ],
        flatpaks: &[],
    },
    Known {
        name: "Sublime Text",
        commands: &["subl"],
        elsewhere: &["/opt/sublime_text/sublime_text"],
        flatpaks: &["com.sublimetext.three"],
    },
    Known { name: "Typora", commands: &["typora"], elsewhere: &[], flatpaks: &["io.typora.Typora"] },
    Known {
        name: "Visual Studio Code",
        commands: &["code"],
        elsewhere: &["/usr/share/code/bin/code"],
        flatpaks: &["com.visualstudio.code"],
    },
    Known {
        name: "Visual Studio Code (Insiders)",
        commands: &["code-insiders"],
        elsewhere: &[],
        flatpaks: &["com.visualstudio.code.insiders"],
    },
    Known {
        name: "VSCodium",
        commands: &["codium"],
        elsewhere: &["/usr/share/vscodium-bin/bin/codium"],
        flatpaks: &["com.vscodium.codium"],
    },
    Known { name: "VSCodium (Insiders)", commands: &["codium-insiders"], elsewhere: &[], flatpaks: &["com.vscodium.codium-insiders"] },
    Known {
        name: "WebStorm",
        commands: &["webstorm"],
        elsewhere: &["~/.local/share/JetBrains/Toolbox/scripts/webstorm"],
        flatpaks: &["com.jetbrains.WebStorm"],
    },
    Known { name: "Windsurf", commands: &["windsurf"], elsewhere: &[], flatpaks: &[] },
    // Several distributions call it otherwise, as `zed` is a program of ZFS.
    Known { name: "Zed", commands: &["zeditor", "zedit", "zed-editor"], elsewhere: &["~/.local/bin/zed"], flatpaks: &["dev.zed.Zed"] },
];

pub(super) fn find() -> Vec<Editor> {
    look_for(EDITORS).into_iter().map(|(known, path)| Editor { name: known.name.to_owned(), path }).collect()
}
