import QtQuick
import QtQuick.Templates as T
import AsyaForGit

// The line between two panes, which makes the one on its left wider or narrower. It shows `size` and asks with `asked(size)`. By
// keyboard: arrows, Home and End for the limits, Enter or a double click for the first size.
T.Control {
    id: handle

    required property string name
    required property real size
    required property real minimum
    required property real maximum
    required property real initial

    readonly property string spoken: Math.round(size) + " pixels"

    signal asked(real size)
    signal said(string text)

    function ask(wanted: real) {
        const next = Math.round(Math.max(minimum, Math.min(maximum, wanted)))
        if (next !== Math.round(size))
            asked(next)
    }
    function say() {
        Accessible.announce(spoken)
        said(spoken)
    }

    implicitWidth: Theme.splitZone
    focusPolicy: Qt.TabFocus

    background: Item {
        Rectangle {
            objectName: "splitLine"
            anchors { top: parent.top; bottom: parent.bottom; horizontalCenter: parent.horizontalCenter }
            width: handle.visualFocus || drag.active ? Theme.focusRing : Theme.borderWidth
            color: handle.visualFocus || drag.active ? Theme.accent : hover.hovered ? Theme.borderStrong : Theme.border
        }
    }

    HoverHandler {
        id: hover

        cursorShape: Qt.SplitHCursor
    }
    DragHandler {
        id: drag

        property real start: 0
        // In the window: the handle moves along under the pointer.
        readonly property real way: centroid.scenePosition.x - centroid.scenePressPosition.x

        target: null
        yAxis.enabled: false
        onActiveChanged: if (active) start = handle.size
        onWayChanged: if (active) handle.ask(start + way)
    }
    TapHandler {
        objectName: "splitTaps"
        onDoubleTapped: handle.ask(handle.initial)
    }

    Keys.onPressed: (event) => {
        if (event.key === Qt.Key_Left)
            ask(size - Theme.splitStep)
        else if (event.key === Qt.Key_Right)
            ask(size + Theme.splitStep)
        else if (event.key === Qt.Key_Home)
            ask(minimum)
        else if (event.key === Qt.Key_End)
            ask(maximum)
        else if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter)
            ask(initial)
        else
            return
        event.accepted = true
        Qt.callLater(handle.say)
    }

    Accessible.role: Accessible.Splitter
    Accessible.name: name
    Accessible.description: spoken + ". Left and Right change it, Enter resets it"
    Accessible.focusable: true
    Accessible.onIncreaseAction: ask(size + Theme.splitStep)
    Accessible.onDecreaseAction: ask(size - Theme.splitStep)
}
