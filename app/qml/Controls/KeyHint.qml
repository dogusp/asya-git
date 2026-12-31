import QtQuick
import AsyaForGit

// The keys of an action, "Ctrl+Shift+P", in a frame.
Rectangle {
    property string keys

    implicitWidth: words.implicitWidth + 2 * Theme.space6
    implicitHeight: words.implicitHeight
    radius: Theme.radiusSmall
    color: Theme.none
    border.width: Theme.borderWidth
    border.color: enabled ? Theme.borderStrong : Theme.border
    visible: keys.length > 0

    Label {
        id: words

        anchors.centerIn: parent
        textStyle: Label.Xs
        tone: Label.Muted
        weight: Theme.weightRegular
        text: Theme.shownKeys(parent.keys)
        Accessible.ignored: true
    }
    Accessible.ignored: true
}
