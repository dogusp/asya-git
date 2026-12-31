import QtQuick
import AsyaForGit

// Cut, copy and paste of a field. `editor` is its TextInput or TextEdit.
Menu {
    id: root

    required property var editor
    readonly property bool marked: editor.selectedText.length > 0

    title: "Edit"

    MenuItem {
        text: "Undo"
        keys: "Ctrl+Z"
        visible: !root.editor.readOnly
        enabled: root.editor.canUndo
        onTriggered: root.editor.undo()
    }
    MenuItem {
        text: "Redo"
        keys: "Ctrl+Shift+Z"
        visible: !root.editor.readOnly
        enabled: root.editor.canRedo
        onTriggered: root.editor.redo()
    }
    MenuSeparator { visible: !root.editor.readOnly }
    MenuItem {
        text: "Cut"
        keys: "Ctrl+X"
        visible: !root.editor.readOnly
        enabled: root.marked
        onTriggered: root.editor.cut()
    }
    MenuItem {
        text: "Copy"
        keys: "Ctrl+C"
        enabled: root.marked
        onTriggered: root.editor.copy()
    }
    MenuItem {
        text: "Paste"
        keys: "Ctrl+V"
        visible: !root.editor.readOnly
        enabled: root.editor.canPaste
        onTriggered: root.editor.paste()
    }
    MenuSeparator {}
    MenuItem {
        text: "Select all"
        keys: "Ctrl+A"
        enabled: root.editor.length > 0
        onTriggered: root.editor.selectAll()
    }
}
