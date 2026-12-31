import QtQuick
import AsyaForGit

// Something to know before going on, in a frame: a warning in a dialog, an explanation in the settings.
Rectangle {
    id: note

    enum Kind { Info, Warning, Problem }

    property int kind: Note.Info
    property string text
    // A line in bold over the text.
    property string title
    // Buttons and the like under the text.
    default property alias content: extra.data

    readonly property string sign: kind === Note.Info ? "Note" : kind === Note.Warning ? "Warning" : "Error"

    implicitWidth: Theme.dialogNarrow
    implicitHeight: words.implicitHeight + 2 * Theme.space10
    radius: Theme.radiusCard
    color: Theme.raised
    border.width: Theme.borderWidth
    border.color: Theme.borderStrong

    Icon {
        x: Theme.space12
        y: words.y + Math.round((Theme.textMdLine - height) / 2)
        glyph: note.kind === Note.Info ? "info" : "warning"
        color: note.kind === Note.Info ? Theme.accent : note.kind === Note.Warning ? Theme.warning : Theme.negative
    }
    Column {
        id: words

        anchors { left: parent.left; leftMargin: Theme.space12 + Theme.icon + Theme.space10; right: parent.right; rightMargin: Theme.space12; top: parent.top; topMargin: Theme.space10 }
        spacing: Theme.space2

        Label {
            width: parent.width
            visible: text.length > 0
            textStyle: Label.Md
            weight: Theme.weightSemiBold
            text: note.title
            wrapMode: Text.Wrap
            Accessible.ignored: true
        }
        Label {
            objectName: "noteText"
            width: parent.width
            textStyle: Label.Md
            tone: Label.Soft
            text: note.text
            wrapMode: Text.Wrap
            Accessible.ignored: true
        }
        Column {
            id: extra

            width: parent.width
            spacing: Theme.space6
        }
    }

    Accessible.role: Accessible.Note
    Accessible.name: [sign, title, text].filter(part => part.length > 0).join(": ")
}
