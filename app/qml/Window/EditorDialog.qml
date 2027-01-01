pragma ComponentBehavior: Bound

import QtQuick
import AsyaForGit

// "Open in another editor": for this once, with any editor that was found. Enter or a double click opens it.
Dialog {
    id: dialog

    ofRepository: true
    title: "Open in another editor"
    preferredWidth: Theme.dialogNarrow
    defaultButton: done
    cancelButton: leave
    initialFocusItem: pane.view

    readonly property OtherEditor editors: OtherEditor {
        // Another than the usual one is wanted, if there is another. They are found once, and a list that gets new names goes to its first row by itself.
        onShownChanged: if (!loading) pane.currentIndex = names.length === 0 ? -1 : usual === 0 && names.length > 1 ? 1 : 0
    }

    Label {
        width: parent.width
        textStyle: Label.Md
        tone: Label.Soft
        text: "Only this time. Which editor is the usual one stands in the settings."
        wrapMode: Text.Wrap
    }
    ListPane {
        id: pane

        objectName: "editorList"
        width: parent.width
        height: Theme.editorsHeight
        name: "Editors"
        model: dialog.editors.names
        emptyText: dialog.editors.loading ? "Looking for editors…" : "No editor was found on this computer. A command of your own can be set in the settings."
        onOpened: if (done.enabled) done.click()

        delegate: ListRow {
            id: row

            required property string modelData
            readonly property bool usual: index === dialog.editors.usual

            spoken: usual ? modelData + ", the usual one" : modelData

            Label {
                objectName: "editorName"
                anchors { left: parent.left; right: note.left; rightMargin: Theme.space8; verticalCenter: parent.verticalCenter }
                text: row.modelData
                color: row.ink
                elide: Text.ElideRight
            }
            Label {
                id: note

                anchors { right: parent.right; verticalCenter: parent.verticalCenter }
                textStyle: Label.Sm
                text: row.usual ? "The usual one" : ""
                color: row.inkSoft
            }
        }
    }

    buttons: [
        Button {
            objectName: "editorSettings"
            text: "Settings…"
            onClicked: {
                dialog.close()
                Repository.want("settings", "integrations")
            }
        },
        Button { id: leave; objectName: "editorCancel"; text: "Cancel"; onClicked: dialog.close() },
        Button {
            id: done

            objectName: "editorOpen"
            kind: Button.Primary
            text: "Open"
            enabled: pane.currentIndex >= 0
            reason: dialog.editors.loading ? "Editors are still being looked for" : "No editor was found"
            onClicked: {
                dialog.editors.open(pane.currentIndex)
                dialog.close()
            }
        }
    ]
}
