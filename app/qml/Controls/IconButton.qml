pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Templates as T
import AsyaForGit

// A button that is only a picture. `text` is its name, for the tooltip and for screen readers. Its square is 28 px, what takes
// the click 32.
T.Button {
    id: control

    property string glyph
    property int glyphSize: Theme.icon
    property string keys
    // It holds something open or on.
    property bool active: false
    // On a chosen row, whose fill is the accent.
    property bool onAccent: false
    property bool showsToolTip: true
    // In a row of a ListPane: it never takes the keyboard, so what it does has to be in the row's menu as well.
    property bool inRow: false

    readonly property color ink: !enabled ? Theme.faint : onAccent ? Theme.accentOn : hovered || active || down ? Theme.text : Theme.muted

    implicitWidth: Theme.iconButtonTarget
    implicitHeight: Theme.iconButtonTarget
    padding: 0
    focusPolicy: inRow ? Qt.NoFocus : Qt.StrongFocus
    hoverEnabled: enabled

    readonly property int inset: Math.round((Theme.iconButtonTarget - Theme.iconButton) / 2)
    leftInset: inset
    rightInset: inset
    topInset: inset
    bottomInset: inset

    contentItem: Item {
        Icon {
            objectName: "buttonIcon"
            anchors.centerIn: parent
            glyph: control.glyph
            size: control.glyphSize
            color: control.ink
        }
    }

    background: Rectangle {
        radius: Theme.radiusControl
        color: control.active && !control.onAccent ? Theme.selectionInactive : Theme.none
        // A contrast theme fills it like its ground.
        border.width: Theme.contrast && control.active ? Theme.borderWidth : 0
        border.color: control.ink

        PressFill {
            hovered: control.enabled && control.hovered
            pressed: control.down
            radius: parent.radius
            frame: control.onAccent ? Theme.accentOn : Theme.accentFill
        }
        FocusRing {
            shown: control.visualFocus
            onAccent: control.onAccent
        }
    }

    // Rows of long lists have such buttons, so the tooltip is only there while it can be wanted.
    Loader {
        active: control.showsToolTip && (control.hovered || control.visualFocus)
        sourceComponent: ToolTip {
            parent: control
            text: control.text
            keys: control.keys
            wanted: !control.down && !control.active
        }
    }

    Keys.onPressed: (event) => {
        if (event.key !== Qt.Key_Return && event.key !== Qt.Key_Enter)
            return
        event.accepted = true
        if (!event.isAutoRepeat)
            click()
    }

    Accessible.role: Accessible.Button
    Accessible.name: text
    Accessible.description: Theme.shownKeys(keys)
    Accessible.onPressAction: control.click()
}
