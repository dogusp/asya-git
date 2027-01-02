import QtQuick
import AsyaForGit

// A sign-in from the choice of a service to an account: in the welcome and in its dialog. Everything but the address of an own server and the
// application registered there is typed in the browser, and nothing here ever asks for a token or a password.
FocusScope {
    id: steps

    readonly property alias session: signIn
    readonly property string step: signIn.step
    readonly property string kindName: signIn.form === "github" ? "GitHub Enterprise" : signIn.form === "gitlab" ? "GitLab" : "Bitbucket Data Center"
    // What has to be chosen when the application is registered (docs/ARCHITECTURE.md §7).
    readonly property string forAdministrator: signIn.form === "github" ? "Register an OAuth app, and switch the device flow on in it."
        : signIn.form === "gitlab" ? "The application must not be confidential, and needs the scopes api and write_repository."
        : "The application is for incoming sign-ins. It needs the permissions to write repositories and to administer projects. The callback address begins with http, as it leads to this computer, and the server has to allow that. The secret ends after 90 days unless a longer time is chosen. After that, everybody signs in once more with the new one."

    signal finished()

    // The first thing to use in this step, for a keyboard whose button is gone.
    function takeKeyboard() {
        const first = step === "form" ? address : step === "code" ? browserButton : step === "choose" ? firstService
                    : step === "failed" ? retryButton : step === "done" ? goOn : stopButton
        first.forceActiveFocus(Qt.TabFocusReason)
    }

    implicitWidth: Theme.dialogNarrow
    implicitHeight: shown.implicitHeight
    onStepChanged: {
        if (activeFocus)
            Qt.callLater(takeKeyboard)
        // The words of this step are there only once everything that goes by it was brought up to date.
        Qt.callLater(say)
    }

    function say() {
        if (spoken.length > 0)
            Accessible.announce(spoken)
    }

    // What a screen reader hears of a new step.
    readonly property string spoken: {
        switch (step) {
        case "starting": return "Asking " + signIn.server
        case "code": return "Your code for " + signIn.server + " is " + Array.from(signIn.code).join(" ") + ". It is copied when you open the browser."
        case "waiting": return "Go on in your browser"
        case "done": return "Signed in as " + signIn.account
        case "failed": return signIn.problem
        default: return ""
        }
    }

    SignIn { id: signIn }

    component Service: Button {
        width: parent?.width ?? 0
        height: Theme.controlLg
        glyph: "web"
    }
    component OwnServer: LinkButton {
        small: true
        Accessible.name: "Sign in to your own server with " + text
    }

    Column {
        id: shown

        width: parent.width
        spacing: Theme.space14

        // 1. Which service.
        Column {
            width: parent.width
            visible: steps.step === "choose"
            spacing: Theme.space8

            Service {
                id: firstService

                objectName: "signInGitHub"
                focus: true
                kind: Button.Primary
                text: "Sign in to GitHub"
                onClicked: signIn.begin("github")
            }
            Service { objectName: "signInGitLab"; visible: signIn.offers("gitlab"); text: "Sign in to GitLab"; onClicked: signIn.begin("gitlab") }
            Service { objectName: "signInBitbucket"; visible: signIn.offers("bitbucket"); text: "Sign in to Bitbucket"; onClicked: signIn.begin("bitbucket") }
            Label {
                width: parent.width
                topPadding: Theme.space8
                textStyle: Label.Md
                tone: Label.Muted
                text: "Your browser opens for it. Asya for Git never sees your password.\nA server of your own, or of your company:"
                wrapMode: Text.Wrap
            }
            Flow {
                width: parent.width
                spacing: Theme.space8

                OwnServer { objectName: "ownGitHub"; text: "GitHub Enterprise"; onClicked: signIn.showForm("github") }
                OwnServer { objectName: "ownGitLab"; visible: signIn.offers("gitlab"); text: "GitLab"; onClicked: signIn.showForm("gitlab") }
                OwnServer { objectName: "ownBitbucket"; visible: signIn.offers("bitbucket-data-center"); text: "Bitbucket Data Center"; onClicked: signIn.showForm("bitbucket-data-center") }
            }
        }

        // 2. An own server.
        Column {
            width: parent.width
            visible: steps.step === "form"
            spacing: Theme.space14

            Label {
                width: parent.width
                tone: Label.Soft
                text: "Somebody has to register Asya for Git once as an application at your " + steps.kindName + " server. Ask its administrator for what is missing here."
                wrapMode: Text.Wrap
            }
            TextField {
                id: address

                objectName: "ownAddress"
                width: parent.width
                label: "Address of the server"
                placeholder: "https://git.example.com"
                problem: signIn.addressProblem
                onAccepted: send.click()
            }
            Row {
                width: parent.width
                visible: callback.text.length > 0
                spacing: Theme.space8

                TextField {
                    id: callback

                    objectName: "ownCallback"
                    width: parent.width - copyCallback.width - parent.spacing
                    label: "Callback address, to register there"
                    mono: true
                    readOnly: true
                    text: signIn.form.length > 0 ? signIn.callback(address.text) : ""
                }
                Button {
                    id: copyCallback

                    anchors.bottom: parent.bottom
                    text: "Copy"
                    onClicked: Shell.copy(callback.text)
                    Accessible.name: "Copy the callback address"
                }
            }
            Note {
                objectName: "ownToldAdministrator"
                width: parent.width
                kind: Note.Info
                title: "For the administrator"
                text: steps.forAdministrator
            }
            TextField {
                id: application

                objectName: "ownId"
                width: parent.width
                label: "Id of the application"
                mono: true
                problem: signIn.idProblem
                onAccepted: send.click()
            }
            TextField {
                id: secret

                objectName: "ownSecret"
                width: parent.width
                visible: signIn.needsSecret
                label: "Secret of the application"
                note: "The one the administrator got when registering it. Not a password or token of yours."
                secret: true
                problem: signIn.secretProblem
                onAccepted: send.click()
            }
            Note {
                objectName: "ownProblem"
                width: parent.width
                visible: text.length > 0
                kind: Note.Problem
                text: signIn.problem
            }
            Row {
                anchors.right: parent.right
                spacing: Theme.space8

                Button {
                    objectName: "ownBack"
                    text: "Back"
                    onClicked: {
                        secret.text = ""
                        signIn.back()
                    }
                }
                Button {
                    id: send

                    objectName: "ownSend"
                    kind: Button.Primary
                    text: "Sign in"
                    onClicked: {
                        signIn.beginOwn(address.text, application.text, secret.text)
                        // It is not needed here any more, unless something was wrong with it.
                        if (steps.step !== "form")
                            secret.text = ""
                    }
                }
            }
        }

        // 3. The code, large and with its server.
        Column {
            width: parent.width
            visible: steps.step === "code"
            spacing: Theme.space12

            Label {
                width: parent.width
                tone: Label.Soft
                text: "Type this code in your browser at"
                wrapMode: Text.Wrap
            }
            Label {
                objectName: "codeServer"
                width: parent.width
                textStyle: Label.Heading
                text: signIn.server
                wrapMode: Text.WrapAnywhere
            }
            Row {
                anchors.horizontalCenter: parent.horizontalCenter
                topPadding: Theme.space12
                bottomPadding: Theme.space12
                spacing: Theme.space14

                // It can be marked with the mouse too.
                TextInput {
                    id: code

                    objectName: "code"
                    anchors.verticalCenter: parent.verticalCenter
                    readOnly: true
                    selectByMouse: true
                    activeFocusOnTab: false
                    color: Theme.text
                    selectionColor: Theme.accent
                    selectedTextColor: Theme.accentOn
                    font.family: Theme.monoFontFamily
                    font.pixelSize: Theme.display
                    font.weight: Theme.weightSemiBold
                    text: signIn.code
                    onTextChanged: copied.stop()
                    Accessible.role: Accessible.StaticText
                    Accessible.name: "Code " + Array.from(signIn.code).join(" ")
                }
                Button {
                    objectName: "copyCode"
                    anchors.verticalCenter: parent.verticalCenter
                    text: copied.running ? "Copied" : "Copy"
                    Accessible.name: copied.running ? "Copied" : "Copy the code"
                    onClicked: {
                        Shell.copy(signIn.code)
                        copied.restart()
                    }

                    Timer { id: copied; interval: 2000 }
                }
            }
            Label {
                width: parent.width
                textStyle: Label.Md
                tone: Label.Muted
                text: "It belongs on that page and nowhere else: give it to nobody who asks for it."
                wrapMode: Text.Wrap
            }
            Button {
                id: browserButton

                objectName: "openBrowser"
                width: parent.width
                height: Theme.controlLg
                kind: signIn.browserOpen ? Button.Ordinary : Button.Primary
                glyph: "web"
                text: signIn.browserOpen ? "Open the browser again" : "Copy the code and open the browser"
                // Copied by this click: Wayland takes nothing for the clipboard that no click or key stands behind.
                onClicked: {
                    Shell.copy(signIn.code)
                    signIn.openBrowser()
                }
            }
        }

        // 4. Waiting, for the server or for the user.
        Spinner {
            objectName: "signInWaiting"
            visible: steps.step === "starting" || steps.step === "waiting" || steps.step === "code" && signIn.browserOpen
            running: visible
            maximumWidth: parent.width
            text: steps.step === "starting" ? "Asking " + signIn.server + "…" : "Waiting for you in the browser…"
        }
        Note {
            objectName: "browserProblem"
            width: parent.width
            visible: text.length > 0 && (steps.step === "waiting" || steps.step === "code")
            kind: Note.Warning
            text: signIn.problem
        }
        Flow {
            width: parent.width
            visible: steps.step === "starting" || steps.step === "waiting" || steps.step === "code"
            spacing: Theme.space8

            Button { id: stopButton; objectName: "signInStop"; text: "Stop"; onClicked: signIn.back() }
            LinkButton {
                objectName: "browserAgain"
                visible: steps.step === "waiting"
                text: "Open the browser again"
                onClicked: signIn.openBrowser()
            }
            LinkButton {
                objectName: "copyAddress"
                visible: signIn.address.length > 0
                text: "Copy the address"
                onClicked: Shell.copy(signIn.address)
            }
        }

        // 5. The end.
        Column {
            width: parent.width
            visible: steps.step === "done"
            spacing: Theme.space14

            Label {
                objectName: "signedIn"
                width: parent.width
                text: "You are signed in to " + signIn.server + " as " + signIn.account + "."
                wrapMode: Text.Wrap
            }
            Note {
                objectName: "untilExit"
                width: parent.width
                visible: signIn.untilExit
                kind: Note.Warning
                title: "It lasts until you close Asya for Git"
                text: "This computer has no store for passwords, or it is locked, so the sign-in is not written down anywhere."
            }
            Button { id: goOn; objectName: "signInGoOn"; anchors.right: parent.right; kind: Button.Primary; text: "Continue"; onClicked: steps.finished() }
        }
        Column {
            width: parent.width
            visible: steps.step === "failed"
            spacing: Theme.space14

            Note { objectName: "signInProblem"; width: parent.width; kind: Note.Problem; title: "You are not signed in"; text: signIn.problem }
            Row {
                anchors.right: parent.right
                spacing: Theme.space8

                Button { objectName: "signInBack"; text: "Back"; onClicked: signIn.back() }
                Button { id: retryButton; objectName: "signInRetry"; kind: Button.Primary; text: "Try again"; onClicked: signIn.retry() }
            }
        }
    }
}
