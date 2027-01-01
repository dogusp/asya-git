import QtQuick
import AsyaForGit

// The message of a commit that is made again, or of several that become one. It stays until that is done: if it fails, what was typed is still here.
Dialog {
    id: dialog

    // What the window gives to every dialog that Rust wants; the message is in Rust.
    property string start
    readonly property alias message: wording

    ofRepository: true
    // What is typed is nowhere else.
    locked: wording.busy
    title: wording.title
    preferredWidth: Theme.dialogMiddle
    defaultButton: save
    initialFocusItem: summary.input
    Component.onCompleted: {
        summary.text = wording.summary
        description.text = wording.description
    }

    CommitWording {
        id: wording

        onFinished: dialog.close()
    }

    TextField {
        id: summary

        objectName: "messageSummary"
        width: parent.width
        label: "Summary"
    }
    TextArea {
        id: description

        objectName: "messageDescription"
        width: parent.width
        label: "Description"
    }
    Note {
        objectName: "messagePushed"
        width: parent.width
        visible: wording.pushed
        kind: Note.Warning
        title: "Others may have these commits"
        text: "They are at the remote already. The next push has to replace those there, and whoever works on them has to fetch anew."
    }

    Spinner {
        objectName: "messageBusy"
        visible: wording.busy
        running: visible
        maximumWidth: parent.width
        text: "Changing the commits…"
    }

    buttons: [
        Button { objectName: "messageCancel"; text: wording.busy ? "Stop" : "Cancel"; onClicked: wording.busy ? wording.stop() : dialog.close() },
        Button {
            id: save

            objectName: "messageSave"
            kind: Button.Primary
            text: wording.button
            enabled: summary.text.trim().length > 0 && !wording.busy
            reason: wording.busy ? "It is being done" : "A commit needs a summary"
            onClicked: wording.save(summary.text, description.text)
        }
    ]
}
