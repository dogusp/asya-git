import QtQuick
import AsyaForGit

// A branch of BranchChoices: its name, and when its last commit was made. Who chooses it names it by `reference`.
ListRow {
    id: row

    required property string name
    required property string when
    required property string reference

    spoken: name + ", " + when

    Label {
        anchors { left: parent.left; right: age.left; rightMargin: Theme.space8; verticalCenter: parent.verticalCenter }
        text: row.name
        color: row.ink
        elide: Text.ElideMiddle
    }
    Label {
        id: age

        anchors { right: parent.right; verticalCenter: parent.verticalCenter }
        textStyle: Label.Sm
        text: row.when
        color: row.inkSoft
    }
}
