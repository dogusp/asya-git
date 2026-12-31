// What the QML module `AsyaForGit` holds. `build.rs` compiles these files into the program and the tests make their import folder
// from the same list. Both include this file and neither uses all of it. Paths are relative to `app/`, and stay so in the module.

/// The module as QML imports it.
#[allow(dead_code)]
const QML_URI: &str = "AsyaForGit";

/// Every QML file, and whether it is a singleton.
#[allow(dead_code)]
const QML_FILES: &[(&str, bool)] = &[
    ("qml/Theme.qml", true),
    ("qml/Controls/Announcer.qml", false),
    ("qml/Controls/Avatar.qml", false),
    ("qml/Controls/Banner.qml", false),
    ("qml/Controls/Button.qml", false),
    ("qml/Controls/CheckBox.qml", false),
    ("qml/Controls/ChoiceCard.qml", false),
    ("qml/Controls/ChoiceGroup.qml", false),
    ("qml/Controls/ContextMenu.qml", false),
    ("qml/Controls/Dialog.qml", false),
    ("qml/Controls/EditMenu.qml", false),
    ("qml/Controls/FieldFrame.qml", false),
    ("qml/Controls/FieldWords.qml", false),
    ("qml/Controls/FloatingSurface.qml", false),
    ("qml/Controls/FocusRing.qml", false),
    ("qml/Controls/Foldout.qml", false),
    ("qml/Controls/GroupHeading.qml", false),
    ("qml/Controls/Icon.qml", false),
    ("qml/Controls/IconButton.qml", false),
    ("qml/Controls/KeyHint.qml", false),
    ("qml/Controls/Label.qml", false),
    ("qml/Controls/LinkButton.qml", false),
    ("qml/Controls/ListPane.qml", false),
    ("qml/Controls/ListRow.qml", false),
    ("qml/Controls/Menu.qml", false),
    ("qml/Controls/MenuBar.qml", false),
    ("qml/Controls/MenuBarItem.qml", false),
    ("qml/Controls/MenuItem.qml", false),
    ("qml/Controls/MenuSeparator.qml", false),
    ("qml/Controls/Note.qml", false),
    ("qml/Controls/Pill.qml", false),
    ("qml/Controls/PopupKeeper.qml", false),
    ("qml/Controls/PressFill.qml", false),
    ("qml/Controls/ProgressBar.qml", false),
    ("qml/Controls/RadioMark.qml", false),
    ("qml/Controls/ScrollBar.qml", false),
    ("qml/Controls/SearchField.qml", false),
    ("qml/Controls/SelectField.qml", false),
    ("qml/Controls/SettingRow.qml", false),
    ("qml/Controls/Spinner.qml", false),
    ("qml/Controls/SplitButton.qml", false),
    ("qml/Controls/SplitHandle.qml", false),
    ("qml/Controls/StateMark.qml", false),
    ("qml/Controls/Switch.qml", false),
    ("qml/Controls/Tabs.qml", false),
    ("qml/Controls/TextArea.qml", false),
    ("qml/Controls/TextField.qml", false),
    ("qml/Controls/TitleBar.qml", false),
    ("qml/Controls/ToolTip.qml", false),
    ("qml/Controls/ToolbarButton.qml", false),
    ("qml/Controls/WindowButton.qml", false),
    ("qml/Window/BannerPlace.qml", false),
    ("qml/Window/CloseDialog.qml", false),
    ("qml/Window/CommandItem.qml", false),
    ("qml/Window/CommandShortcuts.qml", false),
    ("qml/Window/DialogPlace.qml", false),
    ("qml/Window/EditTarget.qml", false),
    ("qml/Window/FailureDialog.qml", false),
    ("qml/Window/FocusParts.qml", false),
    ("qml/Window/FoldoutPlace.qml", false),
    ("qml/Window/Main.qml", false),
    ("qml/Window/MainMenu.qml", false),
    ("qml/Window/ResizeBand.qml", false),
    ("qml/Window/StartProblem.qml", false),
    ("qml/Window/Toolbar.qml", false),
    ("qml/Window/WindowBody.qml", false),
];

/// The Rust files with a bridge to Qt.
#[allow(dead_code)]
const BRIDGE_FILES: &[&str] = &[
    "src/bridge/commands.rs",
    "src/bridge/frame.rs",
    "src/bridge/notices.rs",
    "src/bridge/pictures.rs",
    "src/bridge/session.rs",
    "src/bridge/shell.rs",
    "src/bridge/shortcuts.rs",
    "src/bridge/start.rs",
];

/// C++ for what Qt gives no other way to: the application and its closed engine, the desktop, pictures by a name.
#[allow(dead_code)]
const SHIM_FILES: &[&str] = &["shims/desktop.cpp", "shims/pictures.cpp", "shims/start.cpp"];

/// The part of the window's frame that each system has of its own.
#[allow(dead_code)]
fn system_shims(system: &str) -> &'static [&'static str] {
    match system {
        "windows" => &["shims/frame_windows.cpp"],
        "macos" => &["shims/frame_macos.mm"],
        _ => &["shims/frame_linux.cpp"],
    }
}

/// Icons and fonts.
#[allow(dead_code)]
const RESOURCES: &[&str] = &[
    "resources/fonts/UbuntuSans-Italic-Variable.ttf",
    "resources/fonts/UbuntuSans-Variable.ttf",
    "resources/fonts/UbuntuSansMono-Italic-Variable.ttf",
    "resources/fonts/UbuntuSansMono-Variable.ttf",
    "resources/icons/add-person.svg",
    "resources/icons/appearance.svg",
    "resources/icons/arrow-down.svg",
    "resources/icons/arrow-up.svg",
    "resources/icons/bell.svg",
    "resources/icons/branch.svg",
    "resources/icons/check.svg",
    "resources/icons/chevron-down.svg",
    "resources/icons/chevron-right.svg",
    "resources/icons/chevron-up.svg",
    "resources/icons/close.svg",
    "resources/icons/code.svg",
    "resources/icons/folder.svg",
    "resources/icons/help.svg",
    "resources/icons/info.svg",
    "resources/icons/lock.svg",
    "resources/icons/minus.svg",
    "resources/icons/more.svg",
    "resources/icons/options.svg",
    "resources/icons/person.svg",
    "resources/icons/plus.svg",
    "resources/icons/pull-request.svg",
    "resources/icons/repository.svg",
    "resources/icons/search.svg",
    "resources/icons/spinner.svg",
    "resources/icons/stash.svg",
    "resources/icons/state-added.svg",
    "resources/icons/state-conflicted.svg",
    "resources/icons/state-deleted.svg",
    "resources/icons/state-modified.svg",
    "resources/icons/state-renamed.svg",
    "resources/icons/sync.svg",
    "resources/icons/warning.svg",
    "resources/icons/web.svg",
    "resources/icons/window-maximize.svg",
    "resources/icons/window-restore.svg",
];
