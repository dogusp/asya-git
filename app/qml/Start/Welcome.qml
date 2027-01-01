import QtQuick
import AsyaForGit

// The very first start: the services, or none, then name and email for commits.
StartPage {
    id: welcome

    property bool named: false

    function goOn() {
        named = true
        Qt.callLater(() => nameField.selectAll())
        identity.look()
    }

    title: named ? "Who makes your commits?" : "Welcome to Asya for Git"
    text: named ? "Every commit carries a name and an email address. Everybody who sees the commit sees them too."
                : "Sign in to see your repositories, pull requests and checks. Everything on this computer works without it."
    Component.onCompleted: {
        fill()
        steps.takeKeyboard()
    }

    // What is known is filled in until the user types: an answer that comes later takes nothing away.
    function fill() {
        if (!nameField.typed)
            nameField.text = identity.name
        if (!emailField.typed)
            emailField.text = identity.email
    }

    Identity {
        id: identity

        onShownChanged: welcome.fill()
        onSaved: Repository.endWelcome()
    }

    SignInSteps {
        id: steps

        objectName: "signInSteps"
        width: parent.width
        visible: !welcome.named
        focus: !welcome.named
        onFinished: welcome.goOn()
    }
    LinkButton {
        objectName: "withoutSignIn"
        visible: !welcome.named && steps.step === "choose"
        text: "Continue without signing in"
        onClicked: welcome.goOn()
    }

    Column {
        width: parent.width
        visible: welcome.named
        spacing: Theme.space14

        TextField {
            id: nameField

            objectName: "commitName"
            width: parent.width
            label: "Name"
            property bool typed: false
            onEdited: typed = true
            problem: identity.nameProblem
            enabled: !identity.noGit
            onAccepted: save.click()
        }
        TextField {
            id: emailField

            objectName: "commitEmail"
            width: parent.width
            label: "Email"
            property bool typed: false
            onEdited: typed = true
            problem: identity.emailProblem
            enabled: !identity.noGit
            onAccepted: save.click()
        }
        Note {
            objectName: "identityProblem"
            width: parent.width
            visible: text.length > 0
            kind: Note.Problem
            title: identity.noGit ? "Asya for Git needs Git 2.39 or newer" : ""
            text: identity.problem + (!identity.noGit ? "" : Session.system === "linux" ? " Install the package \"git\" of your system, then look again." : " Install it from git-scm.com, then look again.")
        }
        GitProgram {
            objectName: "welcomeGit"
            width: parent.width
            visible: identity.noGit
            git: GitChoice { onTaken: identity.look() }
        }
        Flow {
            anchors.right: parent.right
            spacing: Theme.space8

            Button {
                objectName: "identityLater"
                text: "Not now"
                onClicked: Repository.endWelcome()
            }
            Button {
                id: save

                objectName: "identitySave"
                kind: Button.Primary
                enabled: !identity.busy
                text: identity.noGit ? "Look again" : "Finish"
                onClicked: identity.noGit ? identity.look() : identity.save(nameField.text, emailField.text)
            }
        }
    }
}
