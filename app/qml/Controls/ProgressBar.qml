import QtQuick
import AsyaForGit

// How far something is, from 0 to 1, or below 0 while nobody knows. `name` says what it is; the words stand beside it.
Item {
    id: bar

    required property string name
    property real value: -1
    readonly property bool known: value >= 0
    readonly property real part: known ? Math.min(1, value) : Theme.progressPart

    implicitWidth: Theme.fieldWidth
    implicitHeight: Theme.progressHeight

    Rectangle {
        anchors.fill: parent
        radius: height / 2
        color: Theme.selectionInactive
        border.width: Theme.contrast ? Theme.borderWidth : 0
        border.color: Theme.borderStrong
        clip: true

        Rectangle {
            id: fill

            objectName: "progressFill"
            width: parent.width * bar.part
            height: parent.height
            radius: height / 2
            color: Theme.controlOn

            // Runs in the scene graph, not in bindings. Without motion it stands still and the words say the rest.
            XAnimator on x {
                running: !bar.known && bar.visible && !Theme.reduceMotion
                from: 0
                to: bar.width - fill.width
                duration: Theme.progressTurn
                loops: Animation.Infinite
                onStopped: fill.x = 0
            }
        }
    }

    Accessible.role: Accessible.ProgressBar
    Accessible.name: name
    Accessible.description: known ? Math.round(part * 100) + " percent" : "Running"
}
