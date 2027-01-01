import QtQuick
import AsyaForGit

// "Remove": from the list only, or its folder too, which goes to the trash. `start` is the repository's key.
Dialog {
    id: dialog

    property string start
    readonly property bool trashes: trash.checkState === CheckBox.On

    title: "Remove " + Repository.nameOf(start)
    preferredWidth: Theme.dialogNarrow
    defaultButton: remove
    cancelButton: cancel

    Label {
        objectName: "removeText"
        width: parent.width
        text: "It goes from the list of Asya for Git. " + (dialog.trashes ? "Its folder goes to the " + Session.trash + ", with all changes and commits that are only there." : "Its folder stays where it is.")
        wrapMode: Text.Wrap
    }
    CheckBox {
        id: trash

        objectName: "removeTrash"
        text: "Move its folder to the " + Session.trash + " too"
        note: Repository.folderOf(dialog.start)
        onAsked: (on) => checkState = on ? CheckBox.On : CheckBox.Off
    }

    buttons: [
        Button { id: cancel; objectName: "removeCancel"; text: "Cancel"; onClicked: dialog.close() },
        Button {
            id: remove

            objectName: "removeRemove"
            kind: dialog.trashes ? Button.Danger : Button.Primary
            text: "Remove"
            onClicked: {
                const key = dialog.start
                const trashes = dialog.trashes
                dialog.close()
                Repository.remove(key, trashes)
            }
        }
    ]
}
