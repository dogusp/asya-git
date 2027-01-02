import QtQuick
import AsyaForGit

// A new worktree: a branch in a folder of its own, beside the others. `start` is the branch it begins with, or nothing. With `moves` the one in the
// folder `start` gets another folder.
Dialog {
    id: dialog

    property string start
    property bool moves: false
    // The user chose the folder; the name of the branch changes it no more.
    property bool folderChosen: false

    ofRepository: true
    locked: form.busy
    title: moves ? "Move the worktree" : "New worktree"
    defaultButton: done
    initialFocusItem: moves ? folder.input : branch.input
    problem: form.problem
    Component.onCompleted: {
        form.begin(moves ? "move" : "worktree", start)
        branch.text = form.usualName
        if (branch.text.length > 0)
            form.check(branch.text)
        folder.text = form.usualFolder
    }

    readonly property GitForm form: GitForm {
        onFinished: dialog.close()
    }

    TextField {
        id: branch

        objectName: "worktreeBranch"
        width: parent.width
        visible: !dialog.moves
        label: "Branch"
        note: dialog.form.becomes.length > 0 ? dialog.form.becomes : dialog.form.about
        problem: dialog.form.nameProblem
        onEdited: {
            dialog.form.check(text)
            if (!dialog.folderChosen)
                folder.text = dialog.form.usualFolder
        }
    }
    FolderField {
        id: folder

        objectName: "worktreeFolder"
        width: parent.width
        label: dialog.moves ? "To" : "Folder"
        note: dialog.moves ? "A folder that is not there yet. Files and changes come along." : "It is made here. All worktrees share commits, branches and stashes."
        title: "Choose a folder for the worktree"
        onEdited: dialog.folderChosen = true
    }
    Spinner {
        objectName: "worktreeBusy"
        visible: dialog.form.busy
        running: visible
        maximumWidth: parent.width
        text: dialog.moves ? "Moving the files…" : "Writing the files…"
    }

    buttons: [
        Button { objectName: "worktreeCancel"; text: dialog.form.busy ? "Stop" : "Cancel"; onClicked: dialog.form.busy ? dialog.form.stop() : dialog.close() },
        Button {
            id: done

            objectName: "worktreeDone"
            kind: Button.Primary
            enabled: dialog.form.ready && !dialog.form.busy && folder.text.trim().length > 0
            reason: dialog.moves ? "Choose a folder first" : "Type a branch first"
            text: dialog.moves ? "Move" : "Create"
            onClicked: dialog.form.submit("", folder.text, false)
        }
    ]
}
