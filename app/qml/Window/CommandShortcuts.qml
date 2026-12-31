pragma ComponentBehavior: Bound

import QtQuick
import QtQml.Models
import AsyaForGit

// The keys of the commands, from the same table as the menus. On a Mac the entries of the system's menu bar have them, but only one each: a second
// one, as Cmd+= for larger text, is here there too. While a dialog is open Qt
// keeps them from the window under it.
Item {
    id: keys

    // A command was chosen by its keys.
    signal used()

    readonly property alias list: list

    Instantiator {
        id: list

        model: ShortcutList {}

        delegate: Shortcut {
            id: shortcut

            required property string command
            required property string also
            required property bool usable
            required property var model

            sequences: [Session.system === "macos" ? "" : model.keys, also].filter(keys => keys.length > 0)
            enabled: usable && sequences.length > 0
            autoRepeat: false
            onActivated: {
                keys.used()
                Commands.run(shortcut.command)
            }
        }
    }
}
