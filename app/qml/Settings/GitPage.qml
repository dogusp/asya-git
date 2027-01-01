import QtQuick
import AsyaForGit

// Name and email for commits, the first branch of new repositories, and which Git is used.
Column {
    id: page

    property bool isSaved: false

    spacing: Theme.space12

    Identity {
        id: identity

        onSaved: page.isSaved = true
    }
    GitChoice {
        id: gitHere

        onShownChanged: {
            if (!firstBranch.input.activeFocus)
                firstBranch.text = gitHere.branch
            if (!gitProgram.input.activeFocus)
                gitProgram.text = gitHere.chosen ? gitHere.program : ""
        }
        onTaken: identity.look()
        Component.onCompleted: look()
    }

    Label {
        width: parent.width
        tone: Label.Soft
        wrapMode: Text.Wrap
        text: "Name and email stand in every commit, in all repositories that have no others. Whoever sees a commit sees them."
    }
    TextField {
        id: nameField

        objectName: "settingsName"
        width: parent.width
        label: "Name"
        text: identity.name
        problem: identity.nameProblem
        enabled: !identity.noGit
        onEdited: page.isSaved = false
        onAccepted: save.click()
    }
    TextField {
        id: emailField

        objectName: "settingsEmail"
        width: parent.width
        label: "Email"
        text: identity.email
        problem: identity.emailProblem
        enabled: !identity.noGit
        onEdited: page.isSaved = false
        onAccepted: save.click()
    }
    Row {
        spacing: Theme.space12

        Button {
            id: save

            objectName: "settingsSave"
            kind: Button.Primary
            text: "Save"
            enabled: !identity.busy && !identity.noGit
            reason: identity.noGit ? "Git is missing" : "One moment…"
            onClicked: identity.save(nameField.text, emailField.text)
        }
        Label {
            anchors.verticalCenter: parent.verticalCenter
            visible: page.isSaved
            tone: Label.Soft
            text: "Saved"
            onVisibleChanged: if (visible) Accessible.announce(text)
        }
    }
    Note {
        width: parent.width
        visible: !identity.noGit && identity.problem.length > 0
        kind: Note.Problem
        text: identity.problem
    }
    TextField {
        id: firstBranch

        objectName: "settingsBranch"
        width: parent.width
        label: "First branch of a new repository"
        placeholder: "main"
        problem: gitHere.branchProblem
        enabled: !identity.noGit
    }
    Connections {
        target: firstBranch.input

        function onEditingFinished() { gitHere.setBranch(firstBranch.text) }
    }
    GitProgram {
        id: gitProgram

        width: parent.width
        git: gitHere
    }
}
