import QtQuick
import QtQuick.Window
import QtQuick.Templates as T
import AsyaForGit

// What the entries of the Edit menu are about: the text field that has the keyboard, or had it before the menus were opened. It says what the
// field can, and does what is chosen.
Item {
    id: target

    // The keyboard is in the menus.
    property bool held: false
    // A TextInput or a TextEdit; they have no type in common.
    property var field: null
    readonly property Item focused: Window.activeFocusItem

    readonly property list<string> facts: {
        if (!field)
            return []
        return [
            "field",
            field.readOnly ? "readOnly" : "",
            field.canUndo ? "canUndo" : "",
            field.canRedo ? "canRedo" : "",
            field.canPaste ? "canPaste" : "",
            field.selectedText.length > 0 ? "selection" : "",
            field.length > 0 ? "text" : ""
        ].filter(fact => fact.length > 0)
    }

    function look() {
        // The bar can have the keyboard a moment before it says so.
        if (!held && !(focused as T.MenuBarItem))
            field = (focused as TextInput) ?? (focused as TextEdit)
    }

    // Whether it was a command for a field.
    function run(command: string): bool {
        const ways = {
            "undo": () => field.undo(),
            "redo": () => field.redo(),
            "cut": () => field.cut(),
            "copy": () => field.copy(),
            "paste": () => field.paste(),
            "select-all": () => field.selectAll()
        }
        if (!(command in ways))
            return false
        if (field)
            ways[command]()
        return true
    }

    onFocusedChanged: look()
    // By then the keyboard is back where it was.
    onHeldChanged: Qt.callLater(target.look)
    onFactsChanged: Commands.reportEditor(facts)
}
