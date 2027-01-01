import QtQuick
import AsyaForGit

// Another name for a repository, in this app alone. `start` is its key.
Dialog {
    id: dialog

    property string start

    title: "Give it another name"
    preferredWidth: Theme.dialogNarrow
    defaultButton: rename
    initialFocusItem: named.input
    Component.onCompleted: {
        named.text = Repository.nameOf(start)
        named.input.selectAll()
    }

    TextField {
        id: named

        objectName: "renameName"
        width: parent.width
        label: "Name"
        note: "Only Asya for Git shows it. Folder and remote keep theirs. Empty gives it the name of its folder again."
    }

    buttons: [
        Button { objectName: "renameCancel"; text: "Cancel"; onClicked: dialog.close() },
        Button {
            id: rename

            objectName: "renameRename"
            kind: Button.Primary
            text: "Rename"
            onClicked: {
                Repository.rename(dialog.start, named.text)
                dialog.close()
            }
        }
    ]
}
