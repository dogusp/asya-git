pragma ComponentBehavior: Bound

import QtQuick
import AsyaForGit

// "Publish the repository": makes it at a service, where it is private unless the user wants otherwise, and sends the branch.
Dialog {
    id: dialog

    // Every dialog that Rust asks for has it. This one is about the open repository.
    property string start
    // The account by its key: others come and go in the list. Empty for none.
    property string account
    readonly property int source: Accounts.keys.indexOf(account)
    readonly property bool signedIn: Accounts.keys.length > 0
    readonly property bool ready: publisher.owners.length > 0 && !publisher.busy
    readonly property var kinds: publisher.hasInternal ? ["private", "internal", "public"] : ["private", "public"]
    property string visibility: "private"
    readonly property bool alwaysPublic: publisher.owners.length > 0 && publisher.alwaysPublic(owner.currentIndex)

    // None was there before, so the next one is that which was waited for.
    property bool waits: true

    function choose(key: string) {
        waits = waits && key.length === 0
        account = key
        owner.currentIndex = 0
        visibility = "private"
        publisher.load(dialog.account)
    }

    ofRepository: true
    title: "Publish the repository"
    defaultButton: signedIn ? publish : signIn
    initialFocusItem: signedIn ? named.input : signIn
    problem: publisher.problem
    Component.onCompleted: {
        named.text = publisher.usualName
        choose(Accounts.keys[0] ?? "")
    }
    onRejected: if (publisher.busy) publisher.stop()

    readonly property Publisher publisher: Publisher {
        onFinished: dialog.close()
    }
    readonly property Connections news: Connections {
        target: Accounts

        function onShownChanged() {
            if (dialog.publisher.busy)
                return
            if (dialog.source < 0)
                // After a sign-out nobody but the user says where it goes instead.
                dialog.choose(dialog.waits ? Accounts.keys[0] ?? "" : "")
            else if (dialog.publisher.owners.length === 0)
                dialog.publisher.load(dialog.account)
            else if (dialog.publisher.needsSignIn)
                // Signed in again: what went wrong for want of it is said no more, and what was chosen stays.
                dialog.publisher.forget()
        }
    }

    Label {
        objectName: "publishSignIn"
        width: parent.width
        visible: !dialog.signedIn
        text: "Sign in to the service where the repository is to be. Until then it is only on this computer."
        wrapMode: Text.Wrap
    }
    Tabs {
        objectName: "publishTabs"
        width: parent.width
        visible: Accounts.keys.length > 1 || dialog.signedIn && dialog.source < 0
        enabled: !dialog.publisher.busy
        name: "Where to"
        tabs: Accounts.keys.map((key, index) => ({ text: Accounts.logins[index] + " · " + Accounts.servers[index] }))
        currentIndex: dialog.source
        onAsked: (index) => dialog.choose(Accounts.keys[index])
    }
    SelectField {
        id: owner

        objectName: "publishOwner"
        width: parent.width
        visible: dialog.signedIn
        enabled: dialog.ready
        label: "Owner"
        placeholder: dialog.publisher.loading ? "Asking " + (Accounts.servers[dialog.source] ?? "") + "…" : "None"
        choices: dialog.publisher.owners.map(text => ({ text: text }))
        currentIndex: 0
        onAsked: (index) => currentIndex = index
    }
    HiddenGroups {
        objectName: "publishHiddenGroups"
        width: parent.width
        visible: dialog.signedIn && !dialog.publisher.busy && needed
        account: dialog.account
        onCameBack: {
            // Another one may stand at the place of the one that was chosen.
            owner.currentIndex = 0
            dialog.publisher.load(dialog.account)
        }
    }
    TextField {
        id: named

        objectName: "publishName"
        width: parent.width
        visible: dialog.signedIn
        enabled: !dialog.publisher.busy
        label: "Name"
        problem: dialog.publisher.nameProblem
        onEdited: dialog.publisher.forget()
    }
    TextField {
        id: about

        objectName: "publishAbout"
        width: parent.width
        visible: dialog.signedIn
        enabled: !dialog.publisher.busy
        label: "Description"
        placeholder: "What it is about, if you like"
    }
    ChoiceGroup {
        objectName: "publishVisibility"
        width: parent.width
        visible: dialog.signedIn && !dialog.alwaysPublic
        enabled: !dialog.publisher.busy
        name: "Who sees it"
        sideBySide: true
        choices: dialog.kinds.map(kind => kind === "private" ? { text: "Private", note: "Only who you let in" }
                                        : kind === "internal" ? { text: "Internal", note: "Everybody who is signed in there" }
                                        : { text: "Public", note: "Everybody on the internet" })
        currentIndex: dialog.kinds.indexOf(dialog.visibility)
        onAsked: (index) => dialog.visibility = dialog.kinds[index]
    }
    Note {
        objectName: "publishAlwaysPublic"
        width: parent.width
        visible: dialog.signedIn && dialog.alwaysPublic
        kind: Note.Warning
        text: "Everybody sees what is put under this owner."
    }
    CheckBox {
        id: ssh

        objectName: "publishSsh"
        visible: dialog.signedIn
        enabled: !dialog.publisher.busy
        text: "Use my SSH key for pushing and pulling"
        note: "Otherwise your sign-in is used, which needs nothing more."
        onAsked: (on) => checkState = on ? CheckBox.On : CheckBox.Off
    }
    Spinner {
        objectName: "publishBusy"
        visible: dialog.publisher.busy
        running: visible
        maximumWidth: parent.width
        text: dialog.publisher.stopping ? "Stopping…" : "Publishing…"
    }

    buttons: [
        Button {
            objectName: "publishCancel"
            text: dialog.publisher.busy ? "Stop" : "Cancel"
            enabled: !dialog.publisher.stopping
            onClicked: dialog.publisher.busy ? dialog.publisher.stop() : dialog.close()
        },
        Button {
            objectName: "publishAgain"
            visible: dialog.source >= 0 && (dialog.publisher.needsSignIn || !dialog.ready) && !dialog.publisher.loading && !dialog.publisher.busy
            text: dialog.publisher.needsSignIn ? "Sign in again…" : "Try again"
            onClicked: dialog.publisher.needsSignIn ? Repository.want("sign-in-again", dialog.account) : dialog.publisher.load(dialog.account)
        },
        Button {
            id: signIn

            objectName: "publishSignInButton"
            visible: !dialog.signedIn
            kind: Button.Primary
            text: "Sign in…"
            onClicked: Repository.want("sign-in", "")
        },
        Button {
            id: publish

            objectName: "publishPublish"
            visible: dialog.signedIn
            kind: Button.Primary
            enabled: dialog.ready
            reason: dialog.source < 0 ? "Choose an account first" : ""
            text: "Publish"
            onClicked: dialog.publisher.publish(owner.currentIndex, named.text, about.text, dialog.alwaysPublic ? "public" : dialog.visibility, ssh.checkState === CheckBox.On)
        }
    ]
}
