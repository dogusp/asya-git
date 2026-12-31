import QtQuick
import QtQuick.Templates as T
import AsyaForGit

// A menu entry for a command of the table in src/commands: its words, keys and state come from there, and so does what it does. For the menu
// bar and the menus of rows alike.
MenuItem {
    id: item

    required property string command
    // In the menu bar, which on a Mac is the system's: that takes an entry and its keys from an Action alone.
    property bool inBar: false
    readonly property var entry: Commands.entries[command]

    text: entry.text
    subject: entry.subject
    keys: entry.keys
    reason: entry.reason
    enabled: entry.usable
    markable: entry.markable
    marked: entry.marked
    action: inBar && Session.system === "macos" ? nativeAction : null
    // With an Action it is that which runs it.
    onTriggered: if (!action) Commands.run(command)

    readonly property T.Action nativeAction: T.Action {
        // An "&" would be taken for the sign of an Alt key.
        text: (item.subject.length > 0 ? item.text + " " + item.subject : item.text).replace(/&/g, "&&")
        shortcut: item.inBar && Session.system === "macos" ? item.keys : ""
        enabled: item.entry.usable
        checkable: item.markable
        checked: item.marked
        onTriggered: Commands.run(item.command)
    }
}
