import QtQuick
import AsyaForGit

// Where the keyboard is: an outline round what it is laid into. Bind `shown` to `visualFocus`, so that a click shows none.
Rectangle {
    id: ring

    objectName: "focusRing"

    property bool shown: false
    // The corner of what it goes round.
    property real targetRadius: Theme.radiusControl
    // Within the edge, for rows that touch each other.
    property bool inside: false
    // On a chosen row, whose fill is the accent. A step further in: at the edge it would run into the ground beside it.
    property bool onAccent: false

    readonly property real outset: onAccent ? -Theme.focusRing : inside ? 0 : Theme.focusRingGap + Theme.focusRing

    anchors.fill: parent
    anchors.margins: -outset
    radius: Math.max(0, targetRadius + outset)
    color: Theme.none
    border.width: Theme.focusRing
    border.color: onAccent ? Theme.accentOn : Theme.accent
    visible: shown

    Accessible.ignored: true
}
