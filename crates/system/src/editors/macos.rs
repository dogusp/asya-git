//! Editors on a Mac, known by the identifiers of their apps.

use super::Editor;
use crate::programs::here::app;

const EDITORS: &[(&str, &[&str])] = &[
    ("Android Studio", &["com.google.android.studio"]),
    ("Aptana Studio", &["aptana.studio"]),
    ("Atom", &["com.github.atom"]),
    ("BBEdit", &["com.barebones.bbedit"]),
    ("Brackets", &["io.brackets.appshell"]),
    ("CLion", &["com.jetbrains.CLion"]),
    ("CodeRunner", &["com.krill.CodeRunner"]),
    ("Cursor", &["com.todesktop.230313mzl4w4u92"]),
    ("DataSpell", &["com.jetbrains.DataSpell"]),
    (
        "Eclipse",
        &[
            "epp.package.java",
            "epp.package.jee",
            "epp.package.cpp",
            "epp.package.committers",
            "epp.package.embedcpp",
            "epp.package.php",
            "epp.package.dsl",
            "epp.package.rcp",
            "epp.package.modeling",
            "epp.package.parallel",
            "epp.package.scout",
        ],
    ),
    ("Emacs", &["org.gnu.Emacs"]),
    ("Fleet", &["Fleet.app"]),
    ("GoLand", &["com.jetbrains.goland"]),
    ("IntelliJ IDEA", &["com.jetbrains.intellij"]),
    ("IntelliJ IDEA Community Edition", &["com.jetbrains.intellij.ce"]),
    ("Lite XL", &["com.lite-xl"]),
    ("MacVim", &["org.vim.MacVim"]),
    ("Neovide", &["com.neovide.neovide"]),
    ("Nova", &["com.panic.Nova"]),
    ("PhpStorm", &["com.jetbrains.PhpStorm"]),
    ("Pulsar", &["dev.pulsar-edit.pulsar"]),
    ("PyCharm", &["com.jetbrains.PyCharm"]),
    ("PyCharm Community Edition", &["com.jetbrains.pycharm.ce"]),
    ("Rider", &["com.jetbrains.rider"]),
    ("RStudio", &["org.rstudio.RStudio", "com.rstudio.desktop"]),
    ("RubyMine", &["com.jetbrains.RubyMine"]),
    ("RustRover", &["com.jetbrains.RustRover"]),
    (
        "SlickEdit",
        &[
            "com.slickedit.SlickEditPro2018",
            "com.slickedit.SlickEditPro2017",
            "com.slickedit.SlickEditPro2016",
            "com.slickedit.SlickEditPro2015",
        ],
    ),
    ("Sublime Text", &["com.sublimetext.4", "com.sublimetext.3", "com.sublimetext.2"]),
    ("TextMate", &["com.macromates.TextMate"]),
    ("Typora", &["abnerworks.Typora"]),
    ("VimR", &["com.qvacua.VimR"]),
    ("Visual Studio Code", &["com.microsoft.VSCode"]),
    ("Visual Studio Code (Insiders)", &["com.microsoft.VSCodeInsiders"]),
    ("VSCodium", &["com.vscodium", "com.visualstudio.code.oss"]),
    ("WebStorm", &["com.jetbrains.WebStorm"]),
    ("Windsurf", &["com.exafunction.windsurf"]),
    ("Xcode", &["com.apple.dt.Xcode"]),
    ("Zed", &["dev.zed.Zed"]),
    ("Zed (Preview)", &["dev.zed.Zed-Preview"]),
];

pub(super) fn find() -> Vec<Editor> {
    let found = EDITORS.iter().filter_map(|(name, identifiers)| {
        let path = identifiers.iter().find_map(|identifier| app(identifier))?;
        Some(Editor { name: (*name).to_owned(), path })
    });
    found.collect()
}
