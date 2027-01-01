import QtQuick
import AsyaForGit

// A new branch, or with `renames` another name for one. `start` is where it begins: the full name of a branch or the id of a commit, and nothing
// for what is checked out.
Dialog {
    id: dialog

    property string start
    property bool renames: false

    ofRepository: true
    locked: form.busy
    title: renames ? "Rename the branch" : "New branch"
    preferredWidth: Theme.dialogNarrow
    defaultButton: done
    initialFocusItem: named.input
    problem: form.problem
    Component.onCompleted: {
        form.begin(renames ? "rename" : "branch", start)
        named.text = form.usualName
        named.input.selectAll()
    }

    readonly property GitForm form: GitForm {
        onFinished: dialog.close()
    }

    TextField {
        id: named

        objectName: "branchName"
        width: parent.width
        label: "Name"
        note: dialog.form.becomes.length > 0 ? dialog.form.becomes : dialog.form.about
        problem: dialog.form.nameProblem
        onEdited: dialog.form.check(text)
    }
    CheckBox {
        id: goes

        objectName: "branchGoes"
        visible: !dialog.renames
        checkState: CheckBox.On
        text: "Switch to it"
        onAsked: (on) => checkState = on ? CheckBox.On : CheckBox.Off
    }

    buttons: [
        Button { objectName: "branchCancel"; text: "Cancel"; enabled: !dialog.form.busy; onClicked: dialog.close() },
        Button {
            id: done

            objectName: "branchDone"
            kind: Button.Primary
            enabled: dialog.form.ready && !dialog.form.busy
            reason: dialog.form.busy ? "It is being done" : "Type a name first"
            text: dialog.renames ? "Rename" : "Create"
            onClicked: dialog.form.submit("", "", goes.checkState === CheckBox.On)
        }
    ]
}
