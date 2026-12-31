import QtQuick
import AsyaForGit

// The circle of one choice of several. The card or row around it takes the click and speaks.
Rectangle {
    property bool on: false

    implicitWidth: Theme.checkBox
    implicitHeight: Theme.checkBox
    radius: width / 2
    color: !on ? Theme.none : enabled ? Theme.controlOn : Theme.selectionInactive
    border.width: on && enabled ? 0 : Theme.borderWidth
    border.color: enabled ? Theme.borderStrong : Theme.faint

    Rectangle {
        objectName: "radioDot"
        anchors.centerIn: parent
        visible: parent.on
        width: Theme.radioDot
        height: Theme.radioDot
        radius: width / 2
        color: parent.enabled ? Theme.accentOn : Theme.faint
    }

    Accessible.ignored: true
}
