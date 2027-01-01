import QtQuick
import AsyaForGit

// Somebody's picture, or their initials while there is none. The picture comes from our own provider by its id, already cut round,
// so that nothing here ever loads an address somebody wrote into a commit.
Rectangle {
    id: avatar

    property string person
    // The id in the image provider "avatar"; empty for none.
    property string picture
    property int size: Theme.avatarSize
    // The name stands beside it.
    property bool decorative: true

    readonly property string initials: {
        const words = person.trim().split(/\s+/).filter(word => word.length > 0)
        if (words.length === 0)
            return "?"
        // By code points: a letter outside the first plane is two units.
        const first = String.fromCodePoint(words[0].codePointAt(0))
        const last = words.length > 1 ? String.fromCodePoint(words[words.length - 1].codePointAt(0)) : ""
        return String(first + last).toLocaleUpperCase()
    }

    implicitWidth: size
    implicitHeight: size
    radius: height / 2
    color: image.status === Image.Ready ? Theme.none : Theme.avatar
    border.width: Theme.contrast ? Theme.borderWidth : 0
    border.color: Theme.borderStrong

    Text {
        objectName: "initials"
        anchors.centerIn: parent
        visible: image.status !== Image.Ready
        text: avatar.initials
        textFormat: Text.PlainText
        font.family: Theme.fontFamily
        font.pixelSize: Math.round(avatar.size * Theme.avatarText)
        font.weight: Theme.weightSemiBold
        color: Theme.textSoft
        Accessible.ignored: true
    }
    Image {
        id: image

        objectName: "picture"
        anchors.fill: parent
        asynchronous: true
        source: avatar.picture.length > 0 ? "image://avatar/" + encodeURIComponent(avatar.picture) : ""
        sourceSize: Qt.size(width * Screen.devicePixelRatio, height * Screen.devicePixelRatio)
        Accessible.ignored: true
    }

    Accessible.role: Accessible.Graphic
    Accessible.name: person
    Accessible.ignored: decorative
}
