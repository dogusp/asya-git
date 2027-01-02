pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Templates as T
import AsyaForGit

// The panel under a button of the toolbar. A scrim lies over all below the toolbar, whose buttons still work, so that one click goes
// from one foldout to the next. Esc or the scrim closes it. The keyboard goes to `initialFocusItem`, usually the filter.
T.Popup {
    id: control

    // The ToolbarButton it hangs from.
    required property Item button
    required property string name
    property int preferredWidth: Theme.foldoutWidth
    property int preferredHeight: Theme.foldoutHeight
    property Item initialFocusItem: null
    // It doesn't float: it is as wide as its button and goes down to the foot of the window, as a pane does. `corner` is the window's.
    property bool docked: false
    property real corner: 0
    readonly property PopupKeeper keeper: PopupKeeper {
        popup: control
        name: control.name
        role: Accessible.Pane
    }

    property real scrimTop: 0
    readonly property real room: (T.Overlay.overlay?.height ?? preferredHeight) - scrimTop - (docked ? 0 : Theme.space24)

    function show(byKeyboard: bool) {
        keeper.prepare(byKeyboard)
        open()
    }

    parent: button
    popupType: T.Popup.Item
    x: 0
    y: button.height
    width: docked ? button.width : Math.max(button.width, preferredWidth)
    height: docked ? room : Math.min(preferredHeight, room)
    margins: 0
    padding: docked ? 0 : Theme.borderWidth
    topPadding: 0
    focus: true
    dim: true
    modal: false
    // While a popup that closes by Esc is open, Qt lets no shortcut of the window through. Here they all go on working, the one that opened it among them, so
    // Esc is heard at the popup's own item, after what has the keyboard in it.
    closePolicy: T.Popup.NoAutoClose
    onAboutToShow: scrimTop = button.mapToItem(null, 0, button.height).y
    Component.onCompleted: keeper.item.Keys.escapePressed.connect(() => control.close())
    onOpened: if (initialFocusItem) keeper.give(initialFocusItem, keeper.reason)

    T.Overlay.modeless: Item {
        Rectangle {
            objectName: "foldoutScrim"
            anchors { fill: parent; topMargin: control.scrimTop }
            color: Theme.scrim

            // It takes every click, so that none reaches the files under it.
            MouseArea {
                anchors.fill: parent
                acceptedButtons: Qt.AllButtons
                hoverEnabled: true
                onPressed: control.close()
                onWheel: (wheel) => wheel.accepted = true
            }
            DropStop {}
        }
    }

    background: Item {
        FloatingSurface {
            anchors.fill: parent
            visible: !control.docked
            large: true
            color: Theme.pane
            radius: Theme.radiusFloating
            topRadius: 0
        }
        Rectangle {
            objectName: "dockedSurface"
            anchors.fill: parent
            visible: control.docked
            color: Theme.window
            bottomLeftRadius: control.corner

            Rectangle {
                anchors { top: parent.top; right: parent.right; bottom: parent.bottom }
                width: Theme.borderWidth
                color: Theme.border
            }
        }
    }
}
