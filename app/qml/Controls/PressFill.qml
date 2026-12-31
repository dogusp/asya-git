import QtQuick
import AsyaForGit

// Hover and press over whatever is underneath. In a contrast theme, which has no colours in between, a frame says it.
Rectangle {
    property bool hovered: false
    property bool pressed: false
    // Its frame in a contrast theme; `accentOn` where the ground is the accent already.
    property color frame: Theme.accentFill

    objectName: "pressFill"
    anchors.fill: parent
    color: pressed ? Theme.press : hovered ? Theme.hover : Theme.none
    border.width: Theme.contrast && (hovered || pressed) ? Theme.focusRing : 0
    border.color: frame

    Behavior on color {
        ColorAnimation { duration: Theme.durationFast }
    }
}
