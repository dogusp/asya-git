import QtQuick
import AsyaForGit

// The folder of a repository is gone: say where it is now, clone it again to where it was, or take it from the list. `start` is its key.
Dialog {
    id: dialog

    property string start
    readonly property string repository: Repository.nameOf(start)
    // Without one nobody knows from where to clone it.
    readonly property string address: Repository.addressOf(start)

    title: "Find " + repository
    defaultButton: find
    initialFocusItem: folder.input
    problem: finder.problem.length > 0 ? finder.problem : cloner.problem
    // Looking at a folder takes a moment, and what comes of it is told here.
    locked: finder.busy
    onRejected: if (cloner.busy) cloner.stop()

    readonly property RepositoryFinder finder: RepositoryFinder {
        onFinished: dialog.close()
    }
    readonly property Cloner cloner: Cloner {
        onFinished: dialog.close()
    }

    Label {
        objectName: "locateText"
        width: parent.width
        text: dialog.cloner.busy ? "Cloning " + dialog.address + " into " + Repository.folderOf(dialog.start)
                                 : "The folder " + Repository.folderOf(dialog.start) + " is not there any more, or is no repository. If you moved it, say where it is now."
        wrapMode: Text.WrapAtWordBoundaryOrAnywhere
    }
    FolderField {
        id: folder

        objectName: "locateFolder"
        width: parent.width
        visible: !dialog.cloner.busy
        enabled: !dialog.finder.busy
        label: "Where it is now"
        title: "Choose the folder of the repository"
        onEdited: {
            dialog.finder.forget()
            dialog.cloner.forget()
        }
    }
    CloneProgress {
        objectName: "locateProgress"
        width: parent.width
        cloner: dialog.cloner
    }

    buttons: [
        Button {
            objectName: "locateRemove"
            visible: !dialog.cloner.busy
            enabled: !dialog.finder.busy
            text: "Remove from the list"
            onClicked: {
                const key = dialog.start
                dialog.close()
                Repository.remove(key, false)
            }
        },
        Button {
            objectName: "locateSignIn"
            visible: dialog.cloner.needsSignIn && !dialog.cloner.busy
            text: "Sign in…"
            onClicked: Repository.want("sign-in", "")
        },
        Button {
            objectName: "locateClone"
            visible: dialog.address.length > 0 && !dialog.cloner.busy
            enabled: !dialog.finder.busy
            text: "Clone again"
            onClicked: {
                dialog.finder.forget()
                dialog.cloner.cloneAgain(dialog.start)
            }
        },
        Button {
            objectName: "locateStop"
            visible: dialog.cloner.busy
            enabled: !dialog.cloner.stopping
            text: "Stop"
            onClicked: dialog.cloner.stop()
        },
        Button {
            id: find

            objectName: "locateFind"
            visible: !dialog.cloner.busy
            kind: Button.Primary
            enabled: !dialog.finder.busy
            text: "Use this folder"
            onClicked: dialog.finder.locate(dialog.start, folder.text)
        }
    ]
}
