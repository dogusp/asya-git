import QtQuick
import QtQuick.Templates as T
import AsyaForGit

// A thin handle at the edge that grows under the pointer. Keys scroll the content itself, so it is no Tab stop.
T.ScrollBar {
    id: control

    readonly property bool held: hovered || pressed
    readonly property int thickness: held ? Theme.scrollHandleWide : Theme.scrollHandle
    readonly property real length: horizontal ? availableWidth : availableHeight

    implicitWidth: Theme.scrollBarWidth
    implicitHeight: Theme.scrollBarWidth
    padding: Theme.space2
    hoverEnabled: true
    visible: policy !== T.ScrollBar.AlwaysOff && size < 1
    // In a history of 100 000 commits it could not be taken any more.
    minimumSize: length > 0 ? Math.min(1, Theme.scrollHandleShortest / length) : 0

    contentItem: Item {
        Rectangle {
            objectName: "scrollHandle"
            anchors { right: parent.right; bottom: parent.bottom }
            width: control.horizontal ? parent.width : control.thickness
            height: control.horizontal ? control.thickness : parent.height
            radius: control.thickness / 2
            color: control.held ? Theme.text : Theme.muted
        }
    }

    Accessible.role: Accessible.ScrollBar
    Accessible.name: "Scroll bar"
}
