pragma ComponentBehavior: Bound

import QtQuick
import AsyaForGit

// What is put aside on this branch: bring it back or throw it away, its files, and the diff of one of them.
FocusScope {
    id: page

    property int corner: 0

    Column {
        id: head

        anchors { left: parent.left; leftMargin: Theme.space16; right: parent.right; rightMargin: Theme.space16; top: parent.top }
        topPadding: Theme.space14
        bottomPadding: Theme.space14
        spacing: Theme.space8

        Label {
            objectName: "stashTitle"
            width: parent.width
            textStyle: Label.Heading
            text: "Stashed changes"
            Accessible.role: Accessible.Heading
        }
        Label {
            width: parent.width
            tone: Label.Muted
            text: Stashed.words
            wrapMode: Text.Wrap
        }
        Note {
            objectName: "stashInTheWay"
            width: parent.width
            visible: text.length > 0
            kind: Note.Warning
            text: Stashed.inTheWay
        }
        Row {
            spacing: Theme.space8

            Button {
                objectName: "stashRestore"
                focus: true
                kind: Button.Primary
                text: "Bring back"
                enabled: Stashed.inTheWay.length === 0
                reason: "Files here have changes too"
                onClicked: Stashed.restore()
            }
            Button {
                objectName: "stashDiscard"
                text: "Discard…"
                onClicked: Stashed.discard()
            }
            Button {
                objectName: "stashClose"
                text: "Hide"
                onClicked: Stashed.show(false)
            }
        }
        Note {
            objectName: "stashProblem"
            width: parent.width
            visible: text.length > 0
            kind: Note.Problem
            title: "Its files can't be shown"
            text: Stashed.problem
        }
    }
    Rectangle {
        id: line

        anchors { left: parent.left; right: parent.right; top: head.bottom }
        height: Theme.borderWidth
        color: Theme.border
    }
    ListPane {
        id: files

        objectName: "stashFiles"
        anchors { left: parent.left; top: line.bottom; bottom: parent.bottom }
        width: Theme.fileListWidth
        name: "Stashed files"
        model: Stashed.files
        emptyText: Stashed.problem.length > 0 ? "" : "Looking for its files…"
        delegate: ListRow {
            id: row

            required property string modelData

            implicitHeight: Theme.rowFile
            spoken: modelData

            Label {
                anchors { left: parent.left; right: parent.right; verticalCenter: parent.verticalCenter }
                textStyle: Label.Md
                text: row.modelData
                color: row.ink
                elide: Text.ElideLeft
            }
        }
        onChosen: (index) => Stashed.look(index)
        // The first one is looked at as soon as they are there.
        onCountChanged: currentIndex = Stashed.current
        Component.onCompleted: currentIndex = Stashed.current
    }
    Rectangle {
        id: edge

        anchors { left: files.right; top: line.bottom; bottom: parent.bottom }
        width: Theme.borderWidth
        color: Theme.border
    }
    DiffView {
        anchors { left: edge.right; right: parent.right; top: line.bottom; bottom: parent.bottom }
        spot: "stash"
        corner: page.corner
    }
}
