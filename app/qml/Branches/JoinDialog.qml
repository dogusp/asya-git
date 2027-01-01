pragma ComponentBehavior: Bound

import QtQuick
import AsyaForGit

// Merge, squash and merge, or rebase: the other branch is chosen in the list, and what would happen is said before it is done. `start` is the
// full name of the branch to begin with.
Dialog {
    id: dialog

    property string start
    // "merge", "squash" or "rebase".
    property string how: "merge"
    property string chosen

    function choose() {
        const key = (pane.view.currentItem as ItemRow)?.key ?? ""
        if (key === chosen)
            return
        chosen = key
        preview.look(how, key)
    }

    ofRepository: true
    title: how === "rebase" ? "Rebase this branch" : how === "squash" ? "Squash and merge" : "Merge into this branch"
    defaultButton: done
    initialFocusItem: search.input
    Component.onCompleted: {
        items.load("branches", "")
        const place = start.length > 0 ? items.placeOf(start) : -1
        pane.currentIndex = place >= 0 ? place : items.first
        pane.view.positionViewAtIndex(Math.max(0, pane.currentIndex), ListView.Contain)
        // The row is made with the next frame.
        Qt.callLater(choose)
    }

    readonly property JoinPreview preview: JoinPreview {}
    readonly property ItemList items: ItemList {
        onShownChanged: if (pane.currentIndex < 0) pane.currentIndex = first
    }

    Label {
        width: parent.width
        textStyle: Label.Md
        tone: Label.Soft
        text: dialog.how === "rebase" ? "The commits that only " + dialog.preview.branch + " has are made again after those of the other branch."
            : dialog.how === "squash" ? "All commits of the other branch come into " + dialog.preview.branch + " as one."
            : "The commits of the other branch come into " + dialog.preview.branch + "."
        wrapMode: Text.Wrap
    }
    SearchField {
        id: search

        objectName: "joinFilter"
        width: parent.width
        name: "Filter branches"
        list: pane
        found: dialog.items.found
        onEdited: {
            dialog.items.filter(text)
            pane.currentIndex = dialog.items.first
        }
    }
    ListPane {
        id: pane

        objectName: "joinList"
        width: parent.width
        height: Theme.listLongest
        name: "Branches"
        model: dialog.items
        groupRole: "group"
        filter: search
        emptyText: dialog.items.loading ? "Looking for branches…" : "No branch has this in its name"
        delegate: ItemRow {}
        onOpened: if (done.enabled) done.click()

        Connections {
            target: pane.view

            function onCurrentItemChanged() {
                dialog.choose()
            }
        }
    }
    Spinner {
        objectName: "joinLooking"
        visible: dialog.preview.loading
        running: visible
        maximumWidth: parent.width
        text: "Looking what would happen…"
    }
    Note {
        objectName: "joinPreview"
        width: parent.width
        visible: dialog.preview.words.length > 0
        kind: dialog.preview.warns ? Note.Warning : Note.Info
        text: dialog.preview.words

        Repeater {
            model: dialog.preview.files

            Label {
                required property string modelData

                width: parent?.width ?? 0
                textStyle: Label.Md
                tone: Label.Muted
                text: modelData
                elide: Text.ElideMiddle
            }
        }
    }

    buttons: [
        Button { objectName: "joinCancel"; text: "Cancel"; onClicked: dialog.close() },
        Button {
            id: done

            objectName: "joinDone"
            kind: Button.Primary
            enabled: dialog.preview.can && !dialog.preview.loading
            reason: dialog.preview.loading ? "It is still being looked at" : dialog.preview.words
            text: dialog.how === "rebase" ? "Rebase" : dialog.how === "squash" ? "Squash and merge into" : "Merge into"
            subject: dialog.preview.branch
            onClicked: {
                dialog.preview.go()
                dialog.close()
            }
        }
    ]
}
