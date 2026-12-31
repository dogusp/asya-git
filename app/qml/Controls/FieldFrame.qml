import QtQuick
import AsyaForGit

// The ground of a field.
Rectangle {
    property bool focused: false
    property bool wrong: false

    radius: Theme.radiusControl
    color: enabled ? Theme.pane : Theme.none
    border.width: Theme.borderWidth
    border.color: !enabled ? Theme.border : wrong ? Theme.negative : Theme.borderStrong

    // A field shows where the keyboard is after a click too: what is typed goes there.
    FocusRing { shown: parent.focused }
}
