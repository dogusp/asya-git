import QtQuick
import AsyaForGit

// Gives what it is laid into a menu, by right click, by the menu key and by Shift+F10. The menu is built when it is first wanted.
Item {
    id: control

    // A Menu.
    required property Component menu
    // Where the menu opens for a key.
    property point keyPlace: Qt.point(0, height)
    readonly property bool open: (loader.item as Menu)?.visible ?? false

    // About to open there: the time to choose what is under the pointer.
    signal wanted(real x, real y, bool byKeyboard)

    function openAt(left: real, top: real, byKeyboard: bool) {
        wanted(left, top, byKeyboard)
        loader.active = true
        const opened = loader.item as Menu
        opened.openAt(control, left, top, byKeyboard)
    }

    function takesKey(event: var): bool {
        return event.key === Qt.Key_Menu || event.key === Qt.Key_F10 && event.modifiers === Qt.ShiftModifier
    }

    anchors.fill: parent

    TapHandler {
        acceptedButtons: Qt.RightButton
        onTapped: (eventPoint) => control.openAt(eventPoint.position.x, eventPoint.position.y, false)
    }

    Connections {
        target: control.enabled && control.parent ? control.parent.Keys : null

        function onPressed(event) {
            if (!control.takesKey(event))
                return
            event.accepted = true
            control.openAt(control.keyPlace.x, control.keyPlace.y, true)
        }
    }

    Loader {
        id: loader

        active: false
        sourceComponent: control.menu
    }
}
