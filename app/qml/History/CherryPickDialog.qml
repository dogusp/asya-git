pragma ComponentBehavior: Bound

import QtQuick
import AsyaForGit

// To which branch commits are cherry-picked. `start` has one a line, the oldest first: the id, and after it the summary.
Dialog {
    id: dialog

    property string start
    readonly property list<string> commits: start.length > 0 ? start.split("\n") : []
    readonly property int count: commits.length
    // More are counted, not named.
    readonly property int named: 5

    // The branch of the row that is marked, by its name: the list can be another one by now.
    function pick() {
        const branch = (choices.view.currentItem as BranchChoiceRow)?.reference ?? ""
        if (!branch || !dialog.opened)
            return
        if (branches.cherryPick(branch, start))
            dialog.close()
        else
            problem = "This branch can't be taken any more. Choose one again."
    }

    ofRepository: true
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
    Column {
        objectName: "pickCommits"
        width: parent.width
        spacing: Theme.space4

        Repeater {
            model: dialog.commits.slice(0, dialog.named)

            delegate: Row {
                id: picked

                required property string modelData
                readonly property int cut: modelData.indexOf(" ")

                width: parent?.width ?? 0
                spacing: Theme.space8

                Label {
                    id: pickedId

                    textStyle: Label.Mono
                    tone: Label.Muted
                    text: picked.modelData.slice(0, 7)
                }
                Label {
                    objectName: "pickSummary"
                    width: parent.width - pickedId.width - parent.spacing
                    text: picked.cut < 0 ? "" : picked.modelData.slice(picked.cut + 1)
                    elide: Text.ElideRight
                }
            }
        }
        Label {
            objectName: "pickMore"
            visible: dialog.count > dialog.named
            tone: Label.Muted
            text: "and " + (dialog.count - dialog.named) + " more"
        }
    }
    SearchField {
        id: search

        objectName: "pickFilter"
        width: parent.width
        placeholder: "Filter branches"
        list: choices
        onEdited: {
            dialog.problem = ""
            branches.filter(text)
            choices.currentIndex = choices.count > 0 ? 0 : -1
        }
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
        onOpened: dialog.pick()

        delegate: BranchChoiceRow {}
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
            onClicked: dialog.pick()
        }
    ]
}
