pragma ComponentBehavior: Bound

import QtQuick
import AsyaForGit

// The worktrees under their button: the main one and those beside it. Enter or a click opens one, the menu of a row has the rest. One whose folder
// is missing can only be taken out.
Foldout {
    id: foldout

    function act(key: string, verb: string) {
        if (!foldout.opened || key.length === 0)
            return
        foldout.close()
        items.act(key, verb)
    }

    name: "Worktrees"
    initialFocusItem: search.input
    Component.onCompleted: {
        items.load("worktrees", "")
        pane.currentIndex = items.first
    }

    ItemList {
        id: items

        onShownChanged: if (pane.currentIndex < 0) pane.currentIndex = first
    }

    SearchField {
        id: search

        objectName: "worktreeFilter"
        anchors { left: parent.left; leftMargin: Theme.space12; right: add.left; rightMargin: Theme.space8; top: parent.top; topMargin: Theme.space12 }
        list: pane
        found: items.found
        onEdited: {
            items.filter(text)
            pane.currentIndex = items.first
        }
    }
    Button {
        id: add

        objectName: "worktreeNew"
        anchors { right: parent.right; rightMargin: Theme.space12; top: search.top }
        text: "New worktree"
        enabled: Commands.entries["new-worktree"].usable
        reason: Commands.entries["new-worktree"].reason
        onClicked: {
            foldout.close()
            Commands.run("new-worktree")
        }
    }
    ListPane {
        id: pane

        objectName: "worktreeList"
        anchors { left: parent.left; right: parent.right; top: search.bottom; topMargin: Theme.space8; bottom: trouble.top }
        name: "Worktrees"
        model: items
        groupRole: "group"
        filter: search
        emptyText: items.loading ? "Looking for worktrees…" : items.problem.length > 0 ? "" : "No worktree has this in its name"
        delegate: ItemRow {}
        onOpened: {
            const row = pane.view.currentItem as ItemRow
            foldout.act(row?.key ?? "", row?.has("missing") ? "delete" : "open")
        }
        onTapped: opened(currentIndex)
        menu: Menu {
            id: rowMenu

            // Of the row it was opened on, which can move or go while it is open.
            property string key
            property bool missing: false
            property bool isLocked: false
            property bool isMain: false
            property bool here: false

            title: "Worktree"
            onAboutToShow: {
                const row = pane.view.currentItem as ItemRow
                key = row?.key ?? ""
                missing = row?.has("missing") ?? false
                isLocked = row?.has("locked") ?? false
                isMain = row?.has("main") ?? false
                here = row?.has("here") ?? false
            }

            MenuItem { text: "Open"; enabled: !rowMenu.here && !rowMenu.missing; reason: rowMenu.here ? "It is open already" : "Its folder is missing"; onTriggered: foldout.act(rowMenu.key, "open") }
            MenuSeparator {}
            MenuItem { text: "Open in the editor"; enabled: !rowMenu.missing; reason: "Its folder is missing"; onTriggered: foldout.act(rowMenu.key, "editor") }
            MenuItem { text: "Open in the terminal"; enabled: !rowMenu.missing; reason: "Its folder is missing"; onTriggered: foldout.act(rowMenu.key, "terminal") }
            MenuItem { text: Session.system === "macos" ? "Show in Finder" : Session.system === "windows" ? "Show in Explorer" : "Show in the file manager"; enabled: !rowMenu.missing; reason: "Its folder is missing"; onTriggered: foldout.act(rowMenu.key, "files") }
            MenuItem { text: "Copy the path"; onTriggered: Shell.copy(rowMenu.key) }
            MenuSeparator {}
            MenuItem {
                objectName: "worktreeMove"
                text: "Move…"
                enabled: !rowMenu.isMain && !rowMenu.here && !rowMenu.missing
                reason: rowMenu.isMain ? "The main worktree stays where it is" : rowMenu.here ? "Open another one first" : "Its folder is missing"
                onTriggered: {
                    const key = rowMenu.key
                    foldout.close()
                    Repository.want("move-worktree", key)
                }
            }
            MenuItem {
                objectName: "worktreeLock"
                text: rowMenu.isLocked ? "Unlock" : "Lock…"
                enabled: !rowMenu.isMain
                reason: "The main worktree always stays"
                onTriggered: {
                    if (rowMenu.isLocked) {
                        foldout.act(rowMenu.key, "unlock")
                        return
                    }
                    const key = rowMenu.key
                    foldout.close()
                    Repository.want("lock-worktree", key)
                }
            }
            MenuItem {
                objectName: "worktreeClean"
                text: "Take out all that are missing"
                enabled: rowMenu.missing
                reason: "The folder of this one is there"
                onTriggered: {
                    foldout.close()
                    CheckedOut.cleanUp()
                }
            }
            MenuSeparator {}
            MenuItem {
                objectName: "worktreeDelete"
                text: "Delete…"
                danger: true
                enabled: !rowMenu.isMain && !rowMenu.here
                reason: rowMenu.isMain ? "The main worktree is the repository itself" : "Open another one first"
                onTriggered: foldout.act(rowMenu.key, "delete")
            }
        }
    }
    Note {
        id: trouble

        objectName: "worktreeProblem"
        anchors { left: parent.left; right: parent.right; bottom: parent.bottom; margins: visible ? Theme.space12 : 0 }
        visible: items.problem.length > 0
        height: visible ? implicitHeight : 0
        kind: Note.Problem
        text: items.problem

        Button { small: true; text: "Try again"; onClicked: items.load("worktrees", "") }
    }
}
