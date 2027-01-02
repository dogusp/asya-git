import QtQuick
import AsyaForGit

// A commit in the list: its summary, who made it and when, its tags, and an arrow while nobody else has it.
ListRow {
    id: row

    required property bool ready
    required property string commitId
    required property string summary
    required property string person
    required property string picture
    required property string when
    required property real made
    // One a line.
    required property string tags
    required property bool notPushed
    required property bool merge
    required property bool picked
    readonly property list<string> tagNames: tags.length > 0 ? tags.split("\n") : []
    // As the settings want it.
    property string time: when

    identity: commitId
    implicitHeight: Theme.rowCommit
    chosen: picked

    Column {
        anchors { left: parent.left; right: marks.left; rightMargin: marks.width > 0 ? Theme.space8 : 0; verticalCenter: parent.verticalCenter }
        spacing: Theme.space4
        visible: row.ready

        Label {
            objectName: "commitSummary"
            width: parent.width
            text: row.summary
            color: row.ink
            elide: Text.ElideRight
            maximumLineCount: 1
        }
        Row {
            width: parent.width
            spacing: Theme.space6

            Avatar {
                id: avatar

                size: Theme.avatarSmall
                person: row.person
                picture: row.picture
            }
            Label {
                objectName: "commitBy"
                anchors.verticalCenter: parent.verticalCenter
                width: parent.width - avatar.width - parent.spacing
                textStyle: Label.Sm
                text: row.person + " · " + row.time + (row.merge ? " · merge" : "")
                color: row.inkSoft
                elide: Text.ElideRight
                maximumLineCount: 1
            }
        }
    }
    Row {
        id: marks

        anchors { right: parent.right; verticalCenter: parent.verticalCenter }
        spacing: Theme.space4

        Pill {
            objectName: "commitTag"
            visible: row.tagNames.length > 0
            // A long name must not take the place of the summary.
            width: Math.min(implicitWidth, row.width * 0.3)
            clip: true
            text: row.tagNames[0] ?? ""
        }
        Pill {
            visible: row.tagNames.length > 1
            text: "+" + (row.tagNames.length - 1)
        }
        Pill {
            objectName: "commitNotPushed"
            visible: row.notPushed
            glyph: "arrow-up"
            spoken: "Not pushed yet"
        }
    }
}
