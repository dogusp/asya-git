pragma ComponentBehavior: Bound

import QtQuick
import AsyaForGit

// What a pull request of this branch would have in it, before it is begun: into which branch, its files and their diff, and whether it merges. The button
// opens the service's page for it.
Dialog {
    id: dialog

    readonly property PullPreview preview: PullPreview {}
    // What the window leaves for it, so that files and diff scroll and not the dialog.
    readonly property real roomHere: (parent?.height ?? Theme.previewHeight) - 2 * Theme.dialogMargin - implicitHeaderHeight - implicitFooterHeight

    ofRepository: true
    title: preview.title
    bare: true
    preferredWidth: Theme.previewWidth
    defaultButton: done
    cancelButton: leave
    initialFocusItem: files.view
    problem: preview.problem

    Item {
        width: parent.width
        height: Math.max(Theme.listLongest, Math.min(head.height + Theme.previewHeight, dialog.roomHere))

        Flow {
            id: head

            anchors { left: parent.left; leftMargin: Theme.space20; right: parent.right; rightMargin: Theme.space20 }
            topPadding: Theme.space12
            bottomPadding: Theme.space12
            spacing: Theme.space10

            Label {
                objectName: "previewBranch"
                width: Math.min(implicitWidth, Theme.fieldWidth)
                height: Theme.control
                verticalAlignment: Text.AlignVCenter
                weight: Theme.weightSemiBold
                text: dialog.preview.branch
                elide: Text.ElideMiddle
            }
            Label { height: Theme.control; verticalAlignment: Text.AlignVCenter; tone: Label.Soft; text: "into" }
            BranchPicker {
                objectName: "previewInto"
                name: "Into"
                branch: dialog.preview.target
                onAsked: (reference) => dialog.preview.goInto(reference)
            }
            Spinner {
                objectName: "previewLooking"
                height: Theme.control
                visible: dialog.preview.loading
                running: visible
                maximumWidth: Theme.fieldWidth
                text: "Comparing…"
            }
            Label {
                objectName: "previewCounts"
                height: Theme.control
                verticalAlignment: Text.AlignVCenter
                visible: text.length > 0 && !dialog.preview.loading
                textStyle: Label.Md
                tone: Label.Soft
                text: dialog.preview.counts
            }
            // The sign tells them apart, not the colour alone.
            Label {
                height: Theme.control
                verticalAlignment: Text.AlignVCenter
                visible: dialog.preview.counts.length > 0 && !dialog.preview.loading
                textStyle: Label.Md
                tone: Label.Positive
                text: "+" + dialog.preview.added
                Accessible.name: dialog.preview.added + (dialog.preview.added === 1 ? " line added" : " lines added")
            }
            Label {
                height: Theme.control
                verticalAlignment: Text.AlignVCenter
                visible: dialog.preview.counts.length > 0 && !dialog.preview.loading
                textStyle: Label.Md
                tone: Label.Negative
                text: "\u2212" + dialog.preview.removed
                Accessible.name: dialog.preview.removed + (dialog.preview.removed === 1 ? " line deleted" : " lines deleted")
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

            objectName: "previewFiles"
            anchors { left: parent.left; top: line.bottom; bottom: parent.bottom }
            width: Theme.fileListWidth
            name: "Changed files"
            model: dialog.preview
            emptyText: dialog.preview.loading ? "Looking for the files…" : dialog.preview.problem.length > 0 ? "" : "No file is another"
            delegate: FileRow {}
            onChosen: (index) => dialog.preview.choose(index)

            // What is shown beside it is the chosen row, also after another branch was taken.
            Connections {
                target: dialog.preview

                function onShownChanged() {
                    files.currentIndex = dialog.preview.current
                }
            }
            Component.onCompleted: currentIndex = dialog.preview.current
        }
        Rectangle {
            id: edge

            anchors { left: files.right; top: line.bottom; bottom: parent.bottom }
            width: Theme.borderWidth
            color: Theme.border
        }
        DiffView {
            objectName: "previewDiff"
            anchors { left: edge.right; right: parent.right; top: line.bottom; bottom: parent.bottom }
            visible: dialog.preview.current >= 0
            spot: "preview"
        }
    }

    buttons: [
        Item {
            id: outcome

            readonly property real most: dialog.width - 2 * Theme.space20
            // To the left end, as far as the buttons leave room; with large words it has a line of its own.
            readonly property real beside: Math.floor(most - leave.implicitWidth - done.implicitWidth - 2 * Theme.space8)

            implicitWidth: Math.min(most, Math.max(beside, mark.width + Theme.space8 + Math.ceil(words.implicitWidth)))
            implicitHeight: Theme.control
            visible: dialog.preview.words.length > 0

            Icon {
                id: mark

                anchors.verticalCenter: parent.verticalCenter
                glyph: dialog.preview.warns ? "warning" : dialog.preview.mergeable ? "check" : "info"
                color: dialog.preview.warns ? Theme.warning : dialog.preview.mergeable ? Theme.positive : Theme.muted
            }
            Label {
                id: words

                objectName: "previewWords"
                anchors { left: mark.right; leftMargin: Theme.space8; right: parent.right; verticalCenter: parent.verticalCenter }
                textStyle: Label.Md
                text: dialog.preview.words
                elide: Text.ElideRight
                // It comes after a moment, and nothing else says it.
                onTextChanged: () => { if (words.text.length > 0 && dialog.visible) words.Accessible.announce(words.text) }
            }
        },
        Button { id: leave; objectName: "previewCancel"; text: "Cancel"; onClicked: dialog.close() },
        Button {
            id: done

            objectName: "previewDone"
            kind: Button.Primary
            enabled: dialog.preview.reason.length === 0
            reason: dialog.preview.reason
            text: dialog.preview.action
            onClicked: {
                dialog.preview.begin()
                dialog.close()
            }
        }
    ]
}
