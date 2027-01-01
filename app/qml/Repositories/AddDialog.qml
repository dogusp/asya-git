import QtQuick
import AsyaForGit

// "Add a repository": one that is on this computer already. `start` is a folder that turned out to have none, or empty.
Dialog {
    id: dialog

    property string start

    title: "Add a repository"
    defaultButton: finder.nothingThere ? create : add
    initialFocusItem: folder.input
    problem: finder.problem
    // It takes a moment, and what comes of it is told here.
    locked: finder.busy
    Component.onCompleted: {
        folder.text = start
        if (start.length > 0)
            finder.add(start)
    }

    readonly property RepositoryFinder finder: RepositoryFinder {
        onFinished: dialog.close()
    }

    FolderField {
        id: folder

        objectName: "addFolder"
        width: parent.width
        enabled: !dialog.finder.busy
        label: "Folder"
        title: "Choose the folder of the repository"
        note: "The folder of a repository, or any folder inside it. Nothing in it is changed."
        onEdited: dialog.finder.forget()
    }

    buttons: [
        Button { objectName: "addCancel"; text: "Cancel"; enabled: !dialog.finder.busy; onClicked: dialog.close() },
        Button {
            id: create

            objectName: "addCreate"
            visible: dialog.finder.nothingThere
            kind: Button.Primary
            text: "Create one here…"
            onClicked: {
                const at = folder.text
                dialog.close()
                Repository.want("new-repository", at)
            }
        },
        Button {
            id: add

            objectName: "addAdd"
            visible: !dialog.finder.nothingThere
            kind: Button.Primary
            enabled: !dialog.finder.busy
            text: "Add"
            onClicked: dialog.finder.add(folder.text)
        }
    ]
}
