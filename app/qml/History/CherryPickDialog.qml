pragma ComponentBehavior: Bound

import QtQuick
import AsyaForGit

// To which branch commits are cherry-picked. `start` has their ids, one a line, the oldest first.
Dialog {
    id: dialog

    property string start
    readonly property int count: start.length > 0 ? start.split("\n").length : 0

    function pick(row: int) {
        if (row < 0 || !dialog.opened)
            return
        dialog.close()
        branches.cherryPick(row, start)
    }

    title: count === 1 ? "Cherry-pick 1 commit" : "Cherry-pick " + count + " commits"
    preferredWidth: Theme.dialogNarrow
    defaultButton: choose
    initialFocusItem: search.input

    BranchChoices { id: branches; localOnly: true }

    Label {
        width: parent.width
        tone: Label.Soft
        wrapMode: Text.Wrap
        text: "The branch is checked out, and gets copies of the commits at its end."
    }
    SearchField {
        id: search

        objectName: "pickFilter"
        width: parent.width
        placeholder: "Filter branches"
        list: choices
        onEdited: branches.filter(text)
    }
    ListPane {
        id: choices

        objectName: "pickBranches"
        width: parent.width
        height: Theme.listLongest
        name: "Branches"
        model: branches
        groupRole: "group"
        filter: search
        emptyText: search.text.length > 0 ? "No branch has this in its name" : "There is no other branch"
        onCountChanged: if (currentIndex < 0 || currentIndex >= count) currentIndex = count > 0 ? 0 : -1
        onOpened: (index) => dialog.pick(index)

        delegate: ListRow {
            id: row

            required property string name
            required property string when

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
    }

    buttons: [
        Button { text: "Cancel"; onClicked: dialog.close() },
        Button {
            id: choose

            objectName: "pickChoose"
            kind: Button.Primary
            text: "Cherry-pick"
            enabled: choices.currentIndex >= 0
            reason: "Choose a branch"
            onClicked: dialog.pick(choices.currentIndex)
        }
    ]
}
