pragma ComponentBehavior: Bound

import QtQuick
import AsyaForGit

// The user may not push here: a repository of their own at the service, a fork, to go on in.
Dialog {
    id: dialog

    property string start

    ofRepository: true
    title: "Fork this repository"
    defaultButton: done
    initialFocusItem: owner
    problem: form.problem
    Component.onCompleted: form.begin("fork", start)

    readonly property GitForm form: GitForm {
        onFinished: dialog.close()
    }

    // Somebody signed in from here.
    readonly property Connections news: Connections {
        target: Accounts

        function onShownChanged() {
            if (!dialog.form.ready && !dialog.form.busy)
                dialog.form.begin("fork", dialog.start)
        }
    }

    Label {
        width: parent.width
        text: "A fork is a copy at the service that belongs to you. Your commits stay here and can be pushed there; \"origin\" leads to the fork then, and \"upstream\" to where it came from."
        wrapMode: Text.Wrap
    }
    Label {
        objectName: "forkOfFork"
        width: parent.width
        visible: dialog.form.about.length > 0
        tone: Label.Soft
        text: dialog.form.about
        wrapMode: Text.Wrap
    }
    SelectField {
        id: owner

        objectName: "forkOwner"
        width: parent.width
        enabled: dialog.form.ready && !dialog.form.busy
        label: "Owner"
        placeholder: dialog.form.busy ? "Asking the service…" : "None"
        choices: dialog.form.known.map(text => ({ text: text }))
        currentIndex: 0
        onAsked: (index) => currentIndex = index
    }
    Spinner {
        objectName: "forkBusy"
        visible: dialog.form.busy
        running: visible
        maximumWidth: parent.width
        text: dialog.form.ready ? "Forking…" : "Asking the service…"
    }

    buttons: [
        Button { objectName: "forkCancel"; text: dialog.form.busy && dialog.form.ready ? "Close" : "Cancel"; onClicked: dialog.close() },
        Button {
            objectName: "forkSignIn"
            visible: !dialog.form.ready && !dialog.form.busy
            text: "Sign in…"
            onClicked: Repository.want("sign-in", "")
        },
        Button {
            id: done

            objectName: "forkDone"
            kind: Button.Primary
            enabled: dialog.form.ready && !dialog.form.busy
            text: "Fork"
            onClicked: dialog.form.submit(owner.current?.text ?? "", "", false)
        }
    ]
}
