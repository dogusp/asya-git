pragma ComponentBehavior: Bound

import QtQuick
import AsyaForGit

// The branches under their button, and the pull requests in a tab beside them. Enter or a click switches, the menu of a row has the rest. At the
// foot stands the merge, or what waits in the middle of one.
Foldout {
    id: foldout

    property bool pulls: false

    function showTab(isPulls: bool) {
        pulls = isPulls
        search.text = ""
        items.filter("")
        items.load(isPulls ? "pulls" : "branches", "")
        pane.currentIndex = items.first
    }
    // The second tap of a double one comes after the first has closed it.
    function act(key: string, verb: string) {
        if (!foldout.opened || key.length === 0)
            return
        foldout.close()
        items.act(key, verb)
    }
    function want(dialog: string, key: string) {
        foldout.close()
        Repository.want(dialog, key)
    }
    function run(command: string) {
        foldout.close()
        Commands.run(command)
    }

    name: "Branches"
    initialFocusItem: search.input
    Component.onCompleted: showTab(false)

    ItemList {
        id: items

        // Another filter starts at its first match, and a change from elsewhere leaves the keyboard where it is.
        onShownChanged: if (pane.currentIndex < 0) pane.currentIndex = first
    }

    Tabs {
        id: tabs

        objectName: "branchTabs"
        anchors { left: parent.left; right: parent.right; top: parent.top }
        name: "Branches and pull requests"
        tabs: [{ text: "Branches" }, { text: "Pull requests" }]
        currentIndex: foldout.pulls ? 1 : 0
        onAsked: (index) => foldout.showTab(index === 1)
    }
    SearchField {
        id: search

        objectName: "branchFilter"
        anchors { left: parent.left; leftMargin: Theme.space12; right: add.left; rightMargin: Theme.space8; top: tabs.bottom; topMargin: Theme.space12 }
        list: pane
        found: items.found
        onEdited: {
            items.filter(text)
            pane.currentIndex = items.first
        }
    }
    Button {
        id: add

        objectName: "branchNew"
        anchors { right: parent.right; rightMargin: Theme.space12; top: search.top }
        visible: !foldout.pulls
        width: visible ? implicitWidth : 0
        text: "New branch"
        enabled: Commands.entries["new-branch"].usable
        reason: Commands.entries["new-branch"].reason
        onClicked: foldout.run("new-branch")
    }

    ListPane {
        id: pane

        objectName: "branchList"
        anchors { left: parent.left; right: parent.right; top: search.bottom; topMargin: Theme.space8; bottom: foot.top }
        name: foldout.pulls ? "Pull requests" : "Branches"
        model: items
        groupRole: foldout.pulls ? "" : "group"
        filter: search
        emptyText: items.loading ? (foldout.pulls ? "Asking for the pull requests…" : "Looking for branches…")
                 : items.problem.length > 0 ? ""
                 : items.filtered ? (foldout.pulls ? "No pull request is like this" : "No branch has this in its name")
                 : foldout.pulls ? "No pull request is open" : "No branches yet. The first commit makes one."
        delegate: ItemRow {}
        // Commits from the history: the list opens by itself when they are held over its button. Without the mouse it is "Cherry-pick…" there.
        dropKeys: foldout.pulls ? [] : ["commits"]
        onDropped: (index, place, source) => {
            const key = (view.itemAtIndex(index) as ItemRow)?.key ?? ""
            const commits = (source as CommitBundle)?.ids ?? ""
            foldout.close()
            if (key !== "" && commits !== "")
                items.cherryPick(key, commits)
        }
        onOpened: foldout.act((pane.view.currentItem as ItemRow)?.key ?? "", "open")
        onTapped: foldout.act((pane.view.currentItem as ItemRow)?.key ?? "", "open")
        menu: foldout.pulls ? pullMenu : branchMenu
    }
    Component {
        id: branchMenu

        Menu {
            id: ofBranch

            // Of the row it was opened on, which can move or go while it is open.
            property string key
            property string called
            property bool here: false
            property bool local: true
            property bool isDefault: false
            property bool elsewhere: false
            property bool online: false
            readonly property var service: Commands.entries["view-at-service"]

            title: "Branch"
            onAboutToShow: {
                const row = pane.view.currentItem as ItemRow
                key = row?.key ?? ""
                called = row?.name ?? ""
                here = row?.here ?? false
                local = row?.has("local") ?? false
                isDefault = row?.has("default") ?? false
                elsewhere = row?.has("elsewhere") ?? false
                online = row?.has("online") ?? false
            }

            MenuItem { objectName: "branchSwitch"; text: ofBranch.elsewhere ? "Go to its worktree" : "Switch to it"; enabled: !ofBranch.here; reason: "It is checked out already"; onTriggered: foldout.act(ofBranch.key, "open") }
            MenuItem { objectName: "branchFrom"; text: "New branch from here…"; onTriggered: foldout.want("new-branch", ofBranch.key) }
            MenuItem {
                objectName: "branchWorktree"
                text: "Check out in a new worktree…"
                enabled: !ofBranch.here && !ofBranch.elsewhere
                reason: ofBranch.here ? "It is checked out here already" : "Another worktree has it checked out"
                onTriggered: foldout.want("new-worktree", ofBranch.key)
            }
            MenuSeparator {}
            MenuItem { text: "Merge"; subject: ofBranch.called; enabled: !ofBranch.here && Commands.entries["merge"].usable; reason: ofBranch.here ? "It is checked out" : Commands.entries["merge"].reason; onTriggered: foldout.want("merge", ofBranch.key) }
            MenuItem { text: "Rebase onto"; subject: ofBranch.called; enabled: !ofBranch.here && Commands.entries["rebase"].usable; reason: ofBranch.here ? "It is checked out" : Commands.entries["rebase"].reason; onTriggered: foldout.want("rebase", ofBranch.key) }
            MenuSeparator {}
            MenuItem { objectName: "branchChecks"; text: "Checks…"; onTriggered: foldout.act(ofBranch.key, "checks") }
            MenuItem {
                objectName: "branchBrowser"
                text: "View in the browser"
                enabled: ofBranch.online && ofBranch.service.usable
                reason: ofBranch.service.usable ? "The remote does not have this branch" : ofBranch.service.reason
                onTriggered: foldout.act(ofBranch.key, "browser")
            }
            MenuItem { text: "Copy the name"; onTriggered: Shell.copy(ofBranch.called) }
            MenuItem { objectName: "branchRename"; text: "Rename…"; enabled: ofBranch.local; reason: "It is only at the remote"; onTriggered: foldout.want("rename-branch", ofBranch.key) }
            MenuItem {
                objectName: "branchDelete"
                text: "Delete…"
                danger: true
                enabled: !ofBranch.isDefault && !ofBranch.elsewhere
                reason: ofBranch.isDefault ? "It is the default branch" : "Another worktree has it checked out"
                onTriggered: foldout.act(ofBranch.key, "delete")
            }
        }
    }
    Component {
        id: pullMenu

        Menu {
            id: ofPull

            property string key

            title: "Pull request"
            onAboutToShow: key = (pane.view.currentItem as ItemRow)?.key ?? ""

            MenuItem { text: "Check it out"; onTriggered: foldout.act(ofPull.key, "open") }
            MenuItem { objectName: "pullChecks"; text: "Checks…"; onTriggered: foldout.act(ofPull.key, "checks") }
            MenuItem { objectName: "pullBrowser"; text: "Show in the browser"; onTriggered: foldout.act(ofPull.key, "browser") }
        }
    }

    Column {
        id: foot

        anchors { left: parent.left; right: parent.right; bottom: parent.bottom; margins: Theme.space12 }
        spacing: Theme.space8

        Note {
            objectName: "branchProblem"
            width: parent.width
            visible: items.problem.length > 0
            kind: Note.Problem
            text: items.problem

            Button {
                objectName: "branchAgain"
                small: true
                text: items.needsSignIn ? "Sign in…" : "Try again"
                onClicked: {
                    if (items.needsSignIn) {
                        foldout.close()
                        items.signIn()
                    } else {
                        items.load(foldout.pulls ? "pulls" : "branches", "")
                    }
                }
            }
        }
        Label {
            width: parent.width
            visible: items.partial
            textStyle: Label.Sm
            tone: Label.Muted
            text: "There are more. The others are on the page of the repository."
            wrapMode: Text.Wrap
        }
        Note {
            objectName: "branchWaits"
            width: parent.width
            visible: CheckedOut.waits
            kind: Note.Warning
            title: CheckedOut.title
            text: CheckedOut.words

            Button {
                objectName: "branchSolve"
                small: true
                text: "Look at it…"
                onClicked: foldout.want("solve-conflicts", "")
            }
        }
        Button {
            objectName: "branchHereChecks"
            width: parent.width
            visible: foldout.pulls
            glyph: "check"
            text: "Checks of"
            subject: CheckedOut.branch
            onClicked: foldout.want("checks", "")
        }
        Button {
            objectName: "branchMerge"
            width: parent.width
            visible: !foldout.pulls && !CheckedOut.waits
            glyph: "branch"
            text: "Merge into"
            subject: CheckedOut.branch
            enabled: Commands.entries["merge"].usable
            reason: Commands.entries["merge"].reason
            onClicked: foldout.run("merge")
        }
    }
}
