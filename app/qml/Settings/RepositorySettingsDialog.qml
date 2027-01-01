pragma ComponentBehavior: Bound

import QtQuick
import AsyaForGit

// "Repository settings": what counts for the open repository alone.
SettingsFrame {
    id: dialog

    readonly property RepositorySettings settings: RepositorySettings {}
    // Addresses that were typed and not stored yet, by the name of their remote: the list of remotes can change under them.
    property var typed: ({})

    ofRepository: true
    title: "Repository settings"
    pages: [
        { key: "remotes", text: "Remotes", page: remotes },
        { key: "identity", text: "Name and email", page: identity },
        { key: "ignored", text: "Ignored files", page: ignored },
        { key: "account", text: "Account", page: account }
    ].concat(settings.forked ? [{ key: "fork", text: "Fork", page: fork }] : [])

    Component {
        id: remotes

        Column {
            spacing: Theme.space14

            Label {
                width: parent.width
                visible: dialog.settings.remotes.length === 0
                tone: Label.Soft
                wrapMode: Text.Wrap
                text: "This repository has no remote yet. Publish it, or type the address of one that is there."
            }
            Repeater {
                model: dialog.settings.remotes

                delegate: Column {
                    id: remote

                    required property int index
                    required property string modelData
                    readonly property string address: dialog.settings.addresses[index] ?? ""

                    width: parent?.width ?? 0
                    spacing: Theme.space8

                    StoredField {
                        id: addressField

                        objectName: "remoteAddress"
                        width: parent.width
                        label: remote.modelData
                        name: "Address of " + remote.modelData
                        stored: remote.address
                        mono: true
                        onEdited: dialog.typed[remote.modelData] = text
                        onTouchedChanged: if (!touched) delete dialog.typed[remote.modelData]
                        onAccepted: change.click()
                        Component.onCompleted: {
                            const known = dialog.typed[remote.modelData]
                            if (known === undefined)
                                return
                            touched = true
                            text = known
                        }
                    }
                    Row {
                        spacing: Theme.space8

                        Button {
                            id: change

                            objectName: "remoteChange"
                            text: "Change"
                            enabled: addressField.text.trim() !== remote.address && addressField.text.trim().length > 0
                            reason: "It is the address already"
                            onClicked: dialog.settings.setRemote(remote.modelData, addressField.text, false)
                            Accessible.description: remote.modelData
                        }
                        Button {
                            objectName: "remoteRemove"
                            text: "Remove…"
                            onClicked: dialog.settings.removeRemote(remote.modelData)
                            Accessible.description: remote.modelData
                        }
                    }
                }
            }
            TextField { id: newName; objectName: "newRemoteName"; width: parent.width; label: "Name of a new remote"; placeholder: dialog.settings.remotes.length === 0 ? "origin" : "upstream" }
            TextField { id: newAddress; objectName: "newRemoteAddress"; width: parent.width; label: "Its address"; mono: true; onAccepted: add.click() }
            Button {
                id: add

                objectName: "remoteAdd"
                text: "Add"
                enabled: newName.text.trim().length > 0 && newAddress.text.trim().length > 0
                reason: "Type a name and an address"
                onClicked: dialog.settings.setRemote(newName.text, newAddress.text, true)
            }
            Connections {
                target: dialog.settings

                // Until it is there, what was typed stays.
                function onRemoteAdded(name) {
                    if (newName.text.trim() !== name)
                        return
                    newName.text = ""
                    newAddress.text = ""
                }
            }
            Note { objectName: "remoteProblem"; width: parent.width; visible: text.length > 0; kind: Note.Problem; text: dialog.settings.remoteProblem }
        }
    }
    Component {
        id: identity

        Column {
            id: page

            property bool own: dialog.settings.ownIdentity

            spacing: Theme.space12

            ChoiceGroup {
                objectName: "identityChoice"
                width: parent.width
                name: "Name and email for commits here"
                choices: [{ text: "Those of all my repositories" }, { text: "Others, for this repository alone" }]
                currentIndex: page.own ? 1 : 0
                onAsked: (index) => {
                    page.own = index === 1
                    if (index === 1)
                        return
                    nameField.showStored()
                    emailField.showStored()
                    if (dialog.settings.ownIdentity)
                        dialog.settings.saveIdentity("", "")
                }
            }
            StoredField { id: nameField; objectName: "ownName"; width: parent.width; enabled: page.own; label: "Name"; stored: dialog.settings.name; onAccepted: save.click() }
            StoredField { id: emailField; objectName: "ownEmail"; width: parent.width; enabled: page.own; label: "Email"; stored: dialog.settings.email; problem: dialog.settings.identityProblem; onAccepted: save.click() }
            Button {
                id: save

                objectName: "ownSave"
                kind: Button.Primary
                text: "Save"
                enabled: page.own && nameField.text.trim().length > 0 && emailField.text.trim().length > 0
                reason: page.own ? "Type a name and an email address" : "Those of all your repositories are used"
                onClicked: dialog.settings.saveIdentity(nameField.text, emailField.text)
            }
        }
    }
    Component {
        id: ignored

        Column {
            spacing: Theme.space12

            Label {
                width: parent.width
                tone: Label.Soft
                wrapMode: Text.Wrap
                text: "Git leaves out what .gitignore names. It is a file of the repository, so it counts for everybody who has it. What is in commits already stays there."
            }
            TextField {
                id: pattern

                objectName: "ignorePattern"
                width: parent.width
                label: "Ignore"
                placeholder: "*.log"
                note: "A file, a folder with a slash at its end, or an ending such as *.log"
                problem: dialog.settings.ignoreProblem
                mono: true
                onAccepted: addPattern.click()
            }
            Row {
                spacing: Theme.space8

                Button {
                    id: addPattern

                    objectName: "ignoreAdd"
                    text: "Add"
                    enabled: pattern.text.trim().length > 0
                    reason: "Type what to ignore"
                    onClicked: dialog.settings.ignore(pattern.text)
                }
                Connections {
                    target: dialog.settings

                    function onIgnoredAdded(typed) {
                        if (pattern.text === typed)
                            pattern.text = ""
                    }
                }
                Button { objectName: "ignoreOpen"; text: "Open .gitignore in the editor"; onClicked: dialog.settings.openIgnored() }
            }
        }
    }
    Component {
        id: account

        Column {
            spacing: Theme.space12

            SelectField {
                objectName: "accountChoice"
                width: parent.width
                label: "Account for this repository"
                note: "It pushes and pulls, and asks the service for pull requests and checks."
                placeholder: "Nobody is signed in there"
                choices: [{ text: "By the address of the remote" }].concat(Accounts.keys.map((key, index) => ({ text: Accounts.logins[index] + " at " + Accounts.servers[index] })))
                currentIndex: Accounts.keys.indexOf(dialog.settings.account) + 1
                onAsked: (index) => dialog.settings.useAccount(index === 0 ? "" : Accounts.keys[index - 1])
            }
        }
    }
    Component {
        id: fork

        ChoiceGroup {
            objectName: "forkChoice"
            name: "What the fork is for"
            choices: [
                { text: "To contribute to the project it comes from", note: "New branches, issues and pull requests go by " + (dialog.settings.parentName.length > 0 ? dialog.settings.parentName : "that project") + "." },
                { text: "For work of my own", note: "They go by the fork." }
            ]
            currentIndex: dialog.settings.forParent ? 0 : 1
            onAsked: (index) => dialog.settings.useFork(index === 0)
        }
    }
}
