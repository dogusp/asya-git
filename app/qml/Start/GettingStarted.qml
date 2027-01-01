import QtQuick
import AsyaForGit

// No repository is open. Without any in the list it says how to get one, the most likely way first; with some it leads to the list.
StartPage {
    id: start

    readonly property bool empty: Repository.page !== "choose"

    component Way: Button {
        required property string command

        width: parent?.width ?? 0
        height: Theme.controlLg
        enabled: Commands.entries[command].usable
        reason: Commands.entries[command].reason
        keys: Commands.entries[command].keys
        onClicked: Commands.run(command)
    }

    title: Repository.coming.length > 0 ? "Opening " + Repository.coming + "…" : empty ? "Let's get started" : "No repository is open"
    text: empty ? "Add a repository to Asya for Git and begin to work." : "Choose one from your list, or add another."
    Component.onCompleted: if (!Window.activeFocusItem) first.forceActiveFocus(Qt.OtherFocusReason)

    Way { id: first; objectName: "startChoose"; visible: !start.empty; command: "repositories"; glyph: "repository"; text: "Choose a repository"; kind: Button.Primary }
    Way { objectName: "startClone"; command: "clone-repository"; glyph: "arrow-down"; text: "Clone a repository from the internet"; kind: start.empty ? Button.Primary : Button.Ordinary }
    Way { objectName: "startCreate"; command: "new-repository"; glyph: "plus"; text: "Create a new repository on this computer" }
    Way { objectName: "startAdd"; command: "add-repository"; glyph: "folder"; text: "Add a repository that is on this computer" }
    LinkButton {
        objectName: "startSignIn"
        visible: Accounts.keys.length === 0
        text: "Sign in to see your repositories"
        onClicked: Repository.want("sign-in", "")
    }
}
