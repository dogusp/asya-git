import QtQuick
import AsyaForGit

// Locks the worktree in the folder `start`, so that nothing takes it away while its disk is not there.
Dialog {
    id: dialog

    property string start

    ofRepository: true
    locked: form.busy
    title: "Lock the worktree"
    preferredWidth: Theme.dialogNarrow
    defaultButton: done
    initialFocusItem: why.input
    problem: form.problem
    Component.onCompleted: form.begin("lock", start)

    readonly property GitForm form: GitForm {
        onFinished: dialog.close()
    }

    TextField {
        id: why

        objectName: "lockReason"
        width: parent.width
        label: "Reason"
        placeholder: "It is on a disk that is not always there"
        note: "If you like. It is shown in the list, and before the worktree is moved or deleted."
    }

    buttons: [
        Button { objectName: "lockCancel"; text: "Cancel"; enabled: !dialog.form.busy; onClicked: dialog.close() },
        Button { id: done; objectName: "lockDone"; kind: Button.Primary; enabled: !dialog.form.busy; text: "Lock"; onClicked: dialog.form.submit(why.text, "", false) }
    ]
}
