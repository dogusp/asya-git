import QtQuick
import AsyaForGit

// A row of an ItemList: a branch, a pull request, a worktree or a file with a conflict. Its state is in the words and the picture, never in a
// colour alone.
ListRow {
    id: row

    required property string key
    required property string name
    required property string note
    required property string glyph
    required property bool here
    required property int ahead
    required property int behind
    // Words that the menu of the row depends on.
    required property string traits

    function has(word: string): bool { return traits.split(" ").includes(word) }

    identity: key
    implicitHeight: Math.max(Theme.rowWorktree, words.implicitHeight + Theme.space12)

    Icon {
        id: sign

        anchors.verticalCenter: parent.verticalCenter
        glyph: row.glyph
        color: row.onAccent ? row.ink : row.glyph === "warning" ? Theme.warning : row.inkSoft
    }
    Column {
        id: words

        anchors { left: sign.right; leftMargin: Theme.space10; right: marks.left; rightMargin: Theme.space8; verticalCenter: parent.verticalCenter }

        Label {
            width: parent.width
            text: row.name
            weight: row.here ? Theme.weightSemiBold : Theme.weightRegular
            color: row.ink
            elide: Text.ElideMiddle
        }
        Label {
            width: parent.width
            visible: text.length > 0
            textStyle: Label.Sm
            text: row.note
            color: row.inkSoft
            elide: Text.ElideRight
        }
    }
    Row {
        id: marks

        anchors { right: parent.right; verticalCenter: parent.verticalCenter }
        spacing: Theme.space6

        Pill { visible: row.ahead > 0; glyph: "arrow-up"; text: row.ahead }
        Pill { visible: row.behind > 0; glyph: "arrow-down"; text: row.behind }
    }
}
