import QtQuick
import AsyaForGit

// One setting: its words on the left, its control on the right, or below when both don't fit. Give a control `spoken: row.title`,
// since the words are only drawn here.
Item {
    id: row

    property string title
    property string note
    default property alias content: holder.data
    readonly property bool stacked: width < Theme.settingWidth + Theme.space20 + holder.childrenRect.width

    // The words were clicked: a switch or a check box takes it as its own.
    signal wordsClicked()

    implicitWidth: Theme.dialogMiddle
    implicitHeight: 2 * Theme.space8 + (stacked ? words.implicitHeight + Theme.space8 + holder.height : Math.max(words.implicitHeight, holder.height))

    Column {
        id: words

        y: row.stacked ? Theme.space8 : Math.round((parent.height - height) / 2)
        width: row.stacked ? parent.width : parent.width - holder.width - Theme.space20
        spacing: Theme.space2

        Label {
            objectName: "settingTitle"
            width: parent.width
            text: row.title
            wrapMode: Text.Wrap
            Accessible.ignored: true
        }
        Label {
            objectName: "settingNote"
            width: parent.width
            visible: text.length > 0
            textStyle: Label.Md
            tone: Label.Muted
            text: row.note
            wrapMode: Text.Wrap
            Accessible.ignored: true
        }

        TapHandler { onTapped: row.wordsClicked() }
    }
    Item {
        id: holder

        x: row.stacked ? 0 : parent.width - width
        y: row.stacked ? words.y + words.height + Theme.space8 : Math.round((parent.height - height) / 2)
        width: childrenRect.width
        height: childrenRect.height
    }
}
