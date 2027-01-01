pragma ComponentBehavior: Bound

import QtQuick
import AsyaForGit

// What can be brought back: what was done here last, and from there what was kept of it. `start` is the key of an operation whose contents are wanted
// at once, or nothing. Everything comes back beside what is there: a commit as a new branch, a file as a copy.
Dialog {
    id: dialog

    property string start
    // The one that is looked at. Empty while all are listed.
    property string operation: start
    property string operationName
    readonly property bool looks: operation.length > 0
    readonly property ItemList list: looks ? kept : operations
    readonly property ItemRow last: operationList.view.currentItem as ItemRow
    readonly property ItemRow row: keptList.view.currentItem as ItemRow
    readonly property bool isFile: looks && (row?.has("save") ?? false)

    function look() {
        if (!last?.has("kept"))
            return
        operationName = last.name
        operation = last.key
        keptList.currentIndex = -1
        kept.load("kept", operation)
        keptList.currentIndex = kept.first
        keptList.forceActiveFocus()
    }
    function lookAtAll() {
        operation = ""
        operationList.forceActiveFocus()
    }
    function takeBack() {
        operations.act(last.key, "back")
        // What came of it is told in the window.
        close()
    }
    function makeBranch() {
        kept.act(row.key, "branch")
        close()
    }
    function save() {
        kept.save(row.key, folder.text)
    }

    ofRepository: true
    title: "What can be brought back"
    defaultButton: saveButton.visible && folder.activeFocus ? saveButton : closeButton
    initialFocusItem: looks ? keptList : operationList
    Component.onCompleted: {
        folder.text = Repository.folder
        operations.load("operations", "")
        operationList.currentIndex = operations.first
        if (looks) {
            kept.load("kept", operation)
            keptList.currentIndex = kept.first
        }
    }

    readonly property ItemList operations: ItemList {
        onShownChanged: if (operationList.currentIndex < 0) operationList.currentIndex = first
    }
    readonly property ItemList kept: ItemList {
        onShownChanged: if (keptList.currentIndex < 0) keptList.currentIndex = first
    }

    Label {
        objectName: "backAbout"
        width: parent.width
        tone: Label.Soft
        text: !dialog.looks ? "The last things that were done here. One that something newer came after can't be taken back any more, but what it replaced can still be looked at."
                            : (dialog.operationName.length > 0 ? dialog.operationName + ". " : "") + "This was there before. It comes back beside what is there now, and replaces nothing."
        wrapMode: Text.WrapAtWordBoundaryOrAnywhere
    }
    ListPane {
        id: operationList

        objectName: "operationList"
        width: parent.width
        height: Theme.listLongest
        visible: !dialog.looks
        name: "What was done last"
        model: dialog.operations
        emptyText: dialog.operations.loading ? "Looking…" : dialog.operations.problem.length > 0 ? "" : "Nothing was done here yet that could be brought back"
        delegate: ItemRow {}
        onOpened: dialog.look()
        menu: Menu {
            title: "Operation"

            MenuItem { text: "Take it back"; enabled: dialog.last?.has("back") ?? false; reason: "It can't be taken back in one step"; onTriggered: dialog.takeBack() }
            MenuItem { text: "Look at what was kept"; enabled: dialog.last?.has("kept") ?? false; reason: "Nothing else was kept of it"; onTriggered: dialog.look() }
        }
    }
    ListPane {
        id: keptList

        objectName: "keptList"
        width: parent.width
        height: Theme.listLongest
        visible: dialog.looks
        name: "What was kept"
        model: dialog.kept
        groupRole: "group"
        emptyText: dialog.kept.loading ? "Looking…" : dialog.kept.problem.length > 0 ? "" : "Nothing of it is missing: it is all in the branch that is checked out"
        delegate: ItemRow {}
    }
    Note {
        objectName: "backPartial"
        width: parent.width
        visible: dialog.looks && dialog.kept.partial
        kind: Note.Info
        text: "There is more than is listed here. A new branch from a commit has all that came before it, too."
    }
    Note {
        objectName: "backProblem"
        width: parent.width
        visible: dialog.list.problem.length > 0
        kind: Note.Problem
        text: dialog.list.problem

        Button {
            objectName: "backRetry"
            small: true
            text: "Try again"
            onClicked: dialog.looks ? dialog.kept.load("kept", dialog.operation) : dialog.operations.load("operations", "")
        }
    }
    Flow {
        width: parent.width
        visible: !dialog.looks && operationList.count > 0
        spacing: Theme.space8

        Button { objectName: "backTake"; small: true; text: "Take it back"; enabled: dialog.last?.has("back") ?? false; reason: "It can't be taken back in one step"; onClicked: dialog.takeBack() }
        Button { objectName: "backLook"; small: true; text: "Look at what was kept"; enabled: dialog.last?.has("kept") ?? false; reason: "Nothing else was kept of it"; onClicked: dialog.look() }
    }
    FolderField {
        id: folder

        objectName: "keptFolder"
        width: parent.width
        visible: dialog.isFile
        label: "Save a copy in"
        title: "Choose where the copy goes"
        note: "If there is a file of this name already, the copy gets another one."
        problem: dialog.kept.unsaved
    }
    Label {
        objectName: "keptSaved"
        width: parent.width
        visible: dialog.looks && text.length > 0
        text: dialog.kept.saved
        wrapMode: Text.WrapAtWordBoundaryOrAnywhere
        Accessible.role: Accessible.AlertMessage
    }
    Flow {
        width: parent.width
        visible: dialog.looks
        spacing: Theme.space8

        Button { objectName: "backAll"; small: true; text: "Back to all"; onClicked: dialog.lookAtAll() }
        Button { objectName: "keptBranch"; small: true; visible: dialog.row?.has("commit") ?? false; text: "New branch from it…"; onClicked: dialog.makeBranch() }
        Button { id: saveButton; objectName: "keptSave"; small: true; visible: dialog.isFile; enabled: !dialog.kept.saving; text: "Save a copy"; onClicked: dialog.save() }
    }

    buttons: [
        Button { id: closeButton; objectName: "backClose"; kind: Button.Primary; text: "Close"; onClicked: dialog.close() }
    ]
}
