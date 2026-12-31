import QtQuick
import QtQuick.Templates as T
import AsyaForGit

// The menus of the window. On macOS Qt puts them in the system's bar. Elsewhere Alt and a letter open one; F10, or Alt alone, puts
// the keyboard into the bar and out again. The window hands on its keys for Alt: `keyPressed` and `keyReleased`.
T.MenuBar {
    id: bar

    // The keyboard is in the bar, or Alt is held.
    readonly property bool showsLetters: altDown || focusedIndex >= 0
    property bool altDown: false
    property Item cameFrom: null
    readonly property int focusedIndex: {
        for (let index = 0; index < count; ++index) {
            if (itemAt(index)?.activeFocus)
                return index
        }
        return -1
    }

    // The user went elsewhere: what had the keyboard before the bar is of no concern any more.
    onFocusedIndexChanged: {
        if (focusedIndex >= 0)
            return
        for (let index = 0; index < count; ++index) {
            if (menuAt(index)?.visible)
                return
        }
        cameFrom = null
    }

    function enter() {
        if (count === 0)
            return
        cameFrom = bar.Window.window?.activeFocusItem ?? null
        takeKeyboard((cameFrom as TextInput) ?? (cameFrom as TextEdit))
    }
    // A field drops its selection with the keyboard, and Cut and Copy in the menus are about it.
    function takeKeyboard(field: var) {
        const start = field?.selectionStart ?? 0
        const end = field?.selectionEnd ?? 0
        itemAt(0).forceActiveFocus(Qt.TabFocusReason)
        if (end > start)
            field.select(start, end)
    }
    function leave() {
        const target = cameFrom
        cameFrom = null
        if (target?.visible && target.enabled)
            target.forceActiveFocus(Qt.TabFocusReason)
        else if (focusedIndex >= 0)
            itemAt(focusedIndex).focus = false
    }

    function keyPressed(event: var) {
        altDown = event.key === Qt.Key_Alt && !(event.modifiers & (Qt.ControlModifier | Qt.ShiftModifier | Qt.MetaModifier))
    }
    // Alt alone, with nothing pressed in between.
    function keyReleased(event: var) {
        if (event.key !== Qt.Key_Alt || event.isAutoRepeat || !altDown)
            return
        altDown = false
        event.accepted = true
        if (focusedIndex >= 0)
            leave()
        else
            enter()
    }
    // Alt+Tab takes the release away.
    readonly property bool windowActive: Window.active
    onWindowActiveChanged: altDown = false

    implicitWidth: implicitContentWidth
    implicitHeight: implicitContentHeight
    spacing: 0
    delegate: MenuBarItem {}

    contentItem: Row {
        spacing: bar.spacing

        Repeater {
            model: bar.contentModel
        }
    }

    Shortcut {
        sequence: "F10"
        enabled: bar.visible && Session.system !== "macos"
        onActivated: bar.focusedIndex >= 0 ? bar.leave() : bar.enter()
    }

    Keys.onPressed: (event) => {
        const at = focusedIndex
        if (at < 0)
            return
        if (event.key === Qt.Key_Left)
            itemAt((at - 1 + count) % count).forceActiveFocus(Qt.TabFocusReason)
        else if (event.key === Qt.Key_Right)
            itemAt((at + 1) % count).forceActiveFocus(Qt.TabFocusReason)
        else if (event.key === Qt.Key_Escape)
            leave()
        else if ([Qt.Key_Down, Qt.Key_Up, Qt.Key_Return, Qt.Key_Enter, Qt.Key_Space].includes(event.key))
            (itemAt(at) as T.MenuBarItem).click()
        else
            return
        event.accepted = true
    }

    Accessible.role: Accessible.MenuBar
    Accessible.name: "Menus"
}
