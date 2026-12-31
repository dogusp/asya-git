import QtQuick
import AsyaForGit

// A small count or word: "4", "v1.2", an arrow with how many commits wait. `spoken` says it where the picture carries a meaning.
Rectangle {
    id: pill

    property string text
    property string glyph
    property string spoken: text

    implicitWidth: line.implicitWidth + 2 * Theme.space6
    implicitHeight: words.implicitHeight
    radius: height / 2
    color: Theme.selectionInactive
    // A contrast theme fills it like its ground.
    border.width: Theme.contrast ? Theme.borderWidth : 0
    border.color: Theme.borderStrong

    Row {
        id: line

        anchors.centerIn: parent
        spacing: Theme.space2

        Icon {
            anchors.verticalCenter: parent.verticalCenter
            size: words.font.pixelSize
            glyph: pill.glyph
            color: words.color
        }
        Label {
            id: words

            textStyle: Label.Xs
            text: pill.text
            Accessible.ignored: true
        }
    }

    Accessible.role: Accessible.StaticText
    Accessible.name: spoken
}
