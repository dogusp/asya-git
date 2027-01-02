pragma ComponentBehavior: Bound

import QtQuick
import AsyaForGit

// "Clone a repository": from the list of an account, or by its address. `start` is an address that was handed over, which is only filled in here:
// nothing is cloned before the user says so.
Dialog {
    id: dialog

    property string start
    // The tab: the list of the account with this key, or for an empty one the address. Others come and go in the list of accounts.
    property string account
    readonly property bool byAddress: account.length === 0
    property string chosen
    // No account was there before.
    property bool waits: false
    readonly property string address: byAddress ? typed.text : chosen
    readonly property string target: cloner.target(address, parentFolder.text)

    function choose(key: string) {
        account = key
        cloner.forget()
        chosen = ""
        search.text = ""
        remotes.filter("")
        pane.currentIndex = -1
        if (!byAddress)
            remotes.load(account)
    }
    function take(row: var) {
        chosen = row?.address ?? ""
        cloner.forget()
    }

    title: "Clone a repository"
    preferredWidth: Theme.dialogWide
    defaultButton: go
    initialFocusItem: byAddress ? typed.input : search.input
    problem: cloner.problem
    Component.onCompleted: {
        typed.text = start
        parentFolder.text = cloner.usualFolder
        choose(start.length > 0 ? "" : Accounts.keys[0] ?? "")
        waits = Accounts.keys.length === 0
    }
    onRejected: if (cloner.busy) cloner.stop()

    readonly property Cloner cloner: Cloner {
        onFinished: dialog.close()
    }
    readonly property RemoteList remotes: RemoteList {}
    // Somebody signed in from here, or out somewhere else.
    readonly property Connections news: Connections {
        target: Accounts

        function onShownChanged() {
            // A clone goes on, and an address that was typed stays.
            if (dialog.cloner.busy)
                return
            const waited = dialog.waits
            dialog.waits = Accounts.keys.length === 0
            if (dialog.byAddress) {
                if (waited && !dialog.waits && typed.text.length === 0)
                    dialog.choose(Accounts.keys[0])
            } else if (!Accounts.keys.includes(dialog.account)) {
                dialog.choose("")
            } else if (dialog.remotes.needsSignIn) {
                // The list goes on; the filter and what was chosen stay.
                dialog.remotes.load(dialog.account)
            }
        }
    }

    Tabs {
        objectName: "cloneTabs"
        width: parent.width
        visible: !dialog.cloner.busy && Accounts.keys.length > 0
        name: "Where from"
        tabs: [...Accounts.keys.map((key, index) => ({ text: Accounts.logins[index] + " · " + Accounts.servers[index] })), { text: "Address" }]
        currentIndex: dialog.byAddress ? Accounts.keys.length : Accounts.keys.indexOf(dialog.account)
        onAsked: (index) => dialog.choose(Accounts.keys[index] ?? "")
    }

    // An account's list.
    SearchField {
        id: search

        objectName: "cloneFilter"
        width: parent.width
        visible: !dialog.byAddress && !dialog.cloner.busy
        name: "Filter the repositories"
        list: pane
        found: dialog.remotes.found
        onEdited: {
            dialog.remotes.filter(text)
            pane.currentIndex = -1
            dialog.take(null)
        }
    }
    Rectangle {
        width: parent.width
        height: Theme.listLongest
        visible: search.visible
        color: Theme.pane
        border.width: Theme.borderWidth
        border.color: Theme.border
        radius: Theme.radiusControl

        ListPane {
            id: pane

            objectName: "cloneList"
            anchors { fill: parent; margins: Theme.borderWidth }
            name: "Repositories"
            model: dialog.remotes
            groupRole: "owner"
            filter: search
            emptyText: dialog.remotes.loading || dialog.remotes.problem.length > 0 ? "" : search.text.length > 0 ? "No repository has this in its name" : "This account has no repositories"
            onChosen: dialog.take(view.currentItem)
            onOpened: {
                dialog.take(view.currentItem)
                go.click()
            }
            delegate: ListRow {
                id: row

                required property string name
                required property string about
                required property string address
                required property bool hidden
                required property bool fork
                required property bool archived

                Icon {
                    id: sign

                    anchors.verticalCenter: parent.verticalCenter
                    glyph: row.hidden ? "lock" : row.fork ? "branch" : "repository"
                    color: row.inkSoft
                }
                Label {
                    id: named

                    anchors { left: sign.right; leftMargin: Theme.space10; verticalCenter: parent.verticalCenter }
                    width: Math.min(Math.ceil(implicitWidth), parent.width - sign.width - Theme.space10)
                    text: row.name
                    color: row.ink
                    elide: Text.ElideRight
                }
                Label {
                    anchors { left: named.right; leftMargin: Theme.space10; right: parent.right; verticalCenter: parent.verticalCenter }
                    textStyle: Label.Sm
                    text: (row.archived ? "Archived. " : "") + row.about
                    color: row.inkSoft
                    elide: Text.ElideRight
                    maximumLineCount: 1
                }
            }
        }
    }
    Spinner {
        objectName: "cloneLoading"
        visible: search.visible && dialog.remotes.loading
        running: visible
        maximumWidth: parent.width
        text: "Getting your repositories…"
    }
    Note {
        objectName: "cloneListProblem"
        width: parent.width
        visible: search.visible && text.length > 0
        kind: Note.Warning
        title: "The list is not whole"
        text: dialog.remotes.problem

        Button {
            objectName: "cloneListAgain"
            small: true
            text: dialog.remotes.needsSignIn ? "Sign in again…" : "Try again"
            onClicked: dialog.remotes.needsSignIn ? Repository.want("sign-in-again", dialog.account) : dialog.remotes.load(dialog.account)
        }
    }
    Label {
        objectName: "cloneLeftOut"
        width: parent.width
        visible: search.visible && dialog.remotes.leftOut > 0
        textStyle: Label.Md
        tone: Label.Muted
        text: dialog.remotes.leftOut + " more can't be shown. Use the address for them."
        wrapMode: Text.Wrap
    }

    HiddenGroups {
        objectName: "cloneHiddenGroups"
        width: parent.width
        visible: search.visible && needed
        account: dialog.account
        onCameBack: dialog.remotes.load(dialog.account)
    }

    // An address.
    TextField {
        id: typed

        objectName: "cloneAddress"
        width: parent.width
        visible: dialog.byAddress && !dialog.cloner.busy
        label: "Address"
        placeholder: "https://… or owner/name"
        problem: dialog.cloner.addressProblem
        onEdited: dialog.cloner.forget()
    }
    LinkButton {
        objectName: "cloneSignIn"
        visible: typed.visible && Accounts.keys.length === 0
        text: "Sign in to choose from your repositories"
        onClicked: Repository.want("sign-in", "")
    }

    FolderField {
        id: parentFolder

        objectName: "cloneFolder"
        width: parent.width
        visible: !dialog.cloner.busy
        label: "Where"
        title: "Choose where the repository goes"
        problem: dialog.cloner.folderProblem
        onEdited: dialog.cloner.forget()
    }
    Label {
        objectName: "cloneTarget"
        width: parent.width
        visible: dialog.target.length > 0
        textStyle: Label.Md
        tone: Label.Muted
        text: (dialog.cloner.busy ? "Cloning " + dialog.address + " into " : "It will be in ") + dialog.target
        wrapMode: Text.WrapAtWordBoundaryOrAnywhere
    }

    CloneProgress {
        width: parent.width
        cloner: dialog.cloner
    }

    buttons: [
        Button {
            objectName: "cloneCancel"
            text: dialog.cloner.busy ? "Stop" : "Cancel"
            enabled: !dialog.cloner.stopping
            onClicked: dialog.cloner.busy ? dialog.cloner.stop() : dialog.close()
        },
        Button {
            objectName: "cloneNeedsSignIn"
            visible: dialog.cloner.needsSignIn && !dialog.cloner.busy
            text: "Sign in…"
            onClicked: Repository.want("sign-in", "")
        },
        Button {
            id: go

            objectName: "cloneGo"
            visible: !dialog.cloner.busy
            kind: Button.Primary
            enabled: dialog.address.length > 0
            reason: dialog.byAddress ? "Type an address first" : "Choose a repository first"
            text: "Clone"
            onClicked: if (enabled) dialog.cloner.cloneIt(dialog.address, parentFolder.text, dialog.account)
        }
    ]
}
