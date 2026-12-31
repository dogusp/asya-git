import QtQuick
import QtQuick.Templates as T
import AsyaForGit

// On or off, at once. It shows `on` and asks with `asked(on)`; who keeps the state sets it. SettingRow gives it words.
T.AbstractButton {
    id: control

    property bool on: false
    property string spoken: text
    property string note

    signal asked(bool on)

    implicitWidth: Theme.switchWidth
    implicitHeight: Theme.iconButtonTarget
    padding: 0
    topInset: Math.round((height - Theme.switchHeight) / 2)
    bottomInset: topInset
    focusPolicy: Qt.StrongFocus
    hoverEnabled: enabled
    onClicked: asked(!on)

    contentItem: Item {
        Rectangle {
            readonly property int edge: Math.round((Theme.switchHeight - height) / 2)

            objectName: "switchKnob"
            anchors.verticalCenter: parent.verticalCenter
            x: control.on !== control.mirrored ? parent.width - width - edge : edge
            width: Theme.switchKnob
            height: Theme.switchKnob
            radius: height / 2
            color: !control.enabled ? Theme.faint : control.on ? Theme.accentOn : Theme.muted

            Behavior on x {
                NumberAnimation { duration: Theme.durationFast; easing.type: Theme.easingIn }
            }
        }
    }

    background: Rectangle {
        objectName: "switchTrack"
        radius: height / 2
        color: !control.on ? Theme.none : control.enabled ? Theme.controlOn : Theme.selectionInactive
        border.width: control.on && control.enabled ? 0 : Theme.borderWidth
        border.color: control.enabled ? Theme.borderStrong : Theme.faint

        PressFill {
            hovered: control.enabled && control.hovered
            pressed: control.down
            radius: parent.radius
            frame: control.on ? Theme.accentOn : Theme.accentFill
        }
        FocusRing {
            shown: control.visualFocus
            targetRadius: parent.radius
        }
    }

    Accessible.role: Accessible.Switch
    Accessible.name: spoken
    Accessible.description: note
    Accessible.checkable: true
    Accessible.checked: on
    Accessible.onToggleAction: control.click()
    Accessible.onPressAction: control.click()
}
