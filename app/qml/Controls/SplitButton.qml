import QtQuick
import AsyaForGit

// A button with an arrow beside it for the other choices, which are the `menu`.
FocusScope {
    id: control

    property alias text: main.text
    property alias subject: main.subject
    property alias glyph: main.glyph
    property alias kind: main.kind
    property alias keys: main.keys
    property alias reason: main.reason
    // What the arrow is called: "Other ways to merge".
    required property string menuName
    // It turns off apart from the button: with nothing to push there may be something to fetch.
    property bool menuEnabled: true
    property bool mainEnabled: true
    property Component menu
    readonly property bool open: (loader.item as Menu)?.visible ?? false

    signal clicked()

    function openMenu(byKeyboard: bool) {
        loader.active = true
        const opened = loader.item as Menu
        opened.openAt(control, 0, control.height + Theme.space4, byKeyboard)
    }

    implicitWidth: main.implicitWidth + arrow.implicitWidth
    implicitHeight: main.implicitHeight

    Button {
        id: main

        objectName: "splitMain"
        anchors { left: parent.left; right: arrow.left; top: parent.top; bottom: parent.bottom }
        focus: true
        enabled: control.mainEnabled
        joinedRight: true
        onClicked: control.clicked()

        Keys.onPressed: (event) => {
            if (event.key !== Qt.Key_Down || !(event.modifiers & Qt.AltModifier) || !control.menuEnabled)
                return
            event.accepted = true
            control.openMenu(true)
        }
    }

    Button {
        id: arrow

        objectName: "splitArrow"
        anchors { right: parent.right; top: parent.top; bottom: parent.bottom }
        implicitWidth: Theme.control
        horizontalPadding: 0
        enabled: control.menuEnabled
        kind: main.kind
        glyph: "chevron-down"
        spacing: 0
        joinedLeft: true
        onClicked: control.openMenu(visualFocus)

        Keys.onDownPressed: control.openMenu(true)

        Accessible.role: Accessible.ButtonMenu
        Accessible.name: control.menuName
        Accessible.expandable: true
        Accessible.expanded: control.open
    }

    // Between the two fills.
    Rectangle {
        anchors { right: arrow.left; top: parent.top; bottom: parent.bottom }
        width: Theme.borderWidth
        visible: main.filled
        color: main.enabled || arrow.enabled ? main.ink : Theme.border
        opacity: Theme.splitLineOpacity
    }

    Loader {
        id: loader

        active: false
        sourceComponent: control.menu
    }
}
