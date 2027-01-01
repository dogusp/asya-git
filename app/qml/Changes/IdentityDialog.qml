import QtQuick
import AsyaForGit

// "Name and email": what Git writes into every commit. Asked for where a commit can't be made without them.
Dialog {
    id: dialog

    // What the window gives to every dialog that Rust wants; here there is nothing to begin with.
    property string start

    title: "Name and email"
    preferredWidth: Theme.dialogNarrow
    Component.onCompleted: {
        fill()
        identity.look()
    }
    initialFocusItem: nameField.input
    defaultButton: save
    cancelButton: leave
    problem: identity.problem

    readonly property Identity identity: Identity {
        onShownChanged: dialog.fill()
        onSaved: dialog.close()
    }

    // What is known is filled in until the user types: an answer that comes later takes nothing away.
    function fill() {
        if (!nameField.typed)
            nameField.text = identity.name
        if (!emailField.typed)
            emailField.text = identity.email
    }

    Label {
        width: parent.width
        wrapMode: Text.Wrap
        text: "Git writes them into every commit, in all your repositories. Whoever sees a commit sees them."
    }
    TextField {
        id: nameField

        objectName: "identityName"
        width: parent.width
        label: "Name"
        property bool typed: false
        onEdited: typed = true
        problem: dialog.identity.nameProblem
    }
    TextField {
        id: emailField

        objectName: "identityEmail"
        width: parent.width
        label: "Email"
        property bool typed: false
        onEdited: typed = true
        problem: dialog.identity.emailProblem
    }

    buttons: [
        Button {
            id: leave

            text: "Cancel"
            onClicked: dialog.close()
        },
        Button {
            id: save

            objectName: "identitySave"
            kind: Button.Primary
            text: "Save"
            enabled: !dialog.identity.busy && !dialog.identity.noGit
            reason: dialog.identity.noGit ? "Git is missing" : "Saving…"
            onClicked: dialog.identity.save(nameField.text, emailField.text)
        }
    ]
}
