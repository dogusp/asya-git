pragma ComponentBehavior: Bound

import QtQuick
import AsyaForGit

// The checks of a pull request or a branch, the worst first, each with its state, its time and its page. While one runs they are looked at again and
// again. `start` is the id of a commit or the full name of a branch, and nothing for what is checked out.
Dialog {
    id: dialog

    property string start
    readonly property ItemRow row: pane.view.currentItem as ItemRow

    function act(verb: string) {
        if (row)
            items.act(row.key, verb)
    }

    ofRepository: true
    title: "Checks"
    defaultButton: done
    initialFocusItem: pane
    Component.onCompleted: {
        items.load("checks", start)
        pane.currentIndex = items.first
    }

    readonly property ItemList items: ItemList {
        onShownChanged: if (pane.currentIndex < 0) pane.currentIndex = first
    }

    ListPane {
        id: pane

        objectName: "checkList"
        width: parent.width
        height: Theme.listLongest
        name: "Checks"
        model: dialog.items
        emptyText: dialog.items.loading ? "Asking for the checks…" : dialog.items.problem.length > 0 ? "" : "The service knows no checks for this commit"
        delegate: ItemRow {}
        onOpened: dialog.act("page")
        menu: Menu {
            title: "Check"

            MenuItem { text: "Show its page"; enabled: dialog.row?.has("page") ?? false; reason: "It has no page"; onTriggered: dialog.act("page") }
            MenuItem { text: "Run it again"; enabled: dialog.row?.has("again") ?? false; reason: "The service can't run it again"; onTriggered: dialog.act("again") }
        }
    }
    Note {
        objectName: "checkPartial"
        width: parent.width
        visible: dialog.items.partial
        kind: Note.Warning
        text: "Not all checks are told here, so nobody can say from these that everything passed."
    }
    Note {
        objectName: "checkProblem"
        width: parent.width
        visible: dialog.items.problem.length > 0
        kind: Note.Problem
        text: dialog.items.problem

        Button {
            objectName: "checkRetry"
            small: true
            text: dialog.items.needsSignIn ? "Sign in…" : "Try again"
            onClicked: dialog.items.needsSignIn ? dialog.items.signIn() : dialog.items.load("checks", dialog.start)
        }
    }
    Flow {
        width: parent.width
        visible: pane.count > 0
        spacing: Theme.space8

        Button { objectName: "checkPage"; small: true; text: "Show its page"; enabled: dialog.row?.has("page") ?? false; reason: "It has no page"; onClicked: dialog.act("page") }
        Button { objectName: "checkAgain"; small: true; text: "Run it again"; enabled: dialog.row?.has("again") ?? false; reason: "The service can't run it again"; onClicked: dialog.act("again") }
        Button { objectName: "checkFailedAgain"; small: true; text: "Run all failed ones again"; visible: dialog.items.hasFailed; onClicked: dialog.items.runFailedAgain() }
    }

    buttons: [
        Button { id: done; objectName: "checkClose"; kind: Button.Primary; text: "Close"; onClicked: dialog.close() }
    ]
}
