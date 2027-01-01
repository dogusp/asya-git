pragma ComponentBehavior: Bound

import QtQuick
import AsyaForGit

// What waits in the middle of a merge, a rebase or copied commits: the files with conflicts, a side for each or the editor, and then going on,
// leaving the commit out or giving it all up. Closing it changes nothing; the branches have the way back here. `start` is why it stopped.
Dialog {
    id: dialog

    property string start
    readonly property ItemRow row: files.view.currentItem as ItemRow

    // One that is staged already has nothing to solve.
    readonly property bool solvable: row !== null && !row.has("staged")

    // The file that gets its side now. Once it is solved the next one is chosen, and it stays so if that fails.
    property string solving

    function act(verb: string) {
        if (!row)
            return
        solving = verb === "open" ? "" : row.key
        items.act(row.key, verb)
    }
    function goToNext() {
        const isThere = solving.length > 0 && items.placeOf(solving) >= 0
        if (solving.length === 0 || isThere && row?.key === solving && solvable)
            return
        // The user went to another one meanwhile.
        const went = isThere && row?.key !== solving
        solving = ""
        if (!went)
            files.currentIndex = items.first
    }

    ofRepository: true
    title: CheckedOut.waits ? CheckedOut.title : "Nothing waits any more"
    defaultButton: goOn
    initialFocusItem: files
    Component.onCompleted: {
        items.load("conflicts", "")
        files.currentIndex = items.first
    }

    readonly property ItemList items: ItemList {
        onShownChanged: {
            if (files.currentIndex < 0)
                files.currentIndex = first
            Qt.callLater(dialog.goToNext)
        }
    }
    readonly property Connections news: Connections {
        target: CheckedOut

        // It ended, here or in a terminal.
        function onShownChanged() {
            if (!CheckedOut.waits)
                dialog.close()
        }
    }

    Label {
        width: parent.width
        text: CheckedOut.words
        wrapMode: Text.Wrap
    }
    Note {
        objectName: "solveWhy"
        width: parent.width
        visible: dialog.start.length > 0
        kind: Note.Warning
        text: dialog.start
    }
    ListPane {
        id: files

        objectName: "solveList"
        width: parent.width
        height: Theme.listLongest
        name: "Files with conflicts"
        groupRole: "group"
        model: dialog.items
        emptyText: "No conflict is left. It can go on."
        delegate: ItemRow {}
        onOpened: dialog.act("open")
        menu: Menu {
            title: "File with a conflict"

            MenuItem { text: "Open in the editor"; onTriggered: dialog.act("open") }
            MenuItem { objectName: "solveMarked"; text: "It is solved"; enabled: dialog.row?.has("lines") ?? false; reason: dialog.solvable ? "One side has to be chosen" : "It has no conflict"; onTriggered: dialog.act("solved") }
            MenuSeparator {}
            MenuItem { text: CheckedOut.ours; enabled: CheckedOut.canGoOn && dialog.solvable; reason: "It has no conflict"; onTriggered: dialog.act("ours") }
            MenuItem { text: CheckedOut.theirs; enabled: CheckedOut.canGoOn && dialog.solvable; reason: "It has no conflict"; onTriggered: dialog.act("theirs") }
        }
    }
    Flow {
        width: parent.width
        spacing: Theme.space8
        visible: files.count > 0

        Button { objectName: "solveEditor"; small: true; text: "Open in the editor"; enabled: dialog.row !== null; onClicked: dialog.act("open") }
        Button { objectName: "solveOurs"; small: true; visible: CheckedOut.canGoOn; text: CheckedOut.ours; enabled: dialog.solvable; reason: "It has no conflict"; onClicked: dialog.act("ours") }
        Button { objectName: "solveTheirs"; small: true; visible: CheckedOut.canGoOn; text: CheckedOut.theirs; enabled: dialog.solvable; reason: "It has no conflict"; onClicked: dialog.act("theirs") }
    }

    buttons: [
        Button { objectName: "solveGiveUp"; visible: CheckedOut.canGoOn; text: "Give it up…"; onClicked: CheckedOut.giveUp() },
        Button {
            objectName: "solveSkip"
            visible: CheckedOut.canSkip
            text: "Leave this commit out"
            onClicked: {
                dialog.close()
                CheckedOut.skip()
            }
        },
        // What stops again opens this again.
        Button {
            id: goOn

            objectName: "solveGoOn"
            visible: CheckedOut.canGoOn
            kind: Button.Primary
            text: "Go on"
            enabled: CheckedOut.stuck.length === 0
            reason: CheckedOut.stuck
            onClicked: {
                dialog.close()
                CheckedOut.goOn()
            }
        }
    ]
}
