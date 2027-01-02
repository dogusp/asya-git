import QtQuick
import AsyaForGit

// Repository, worktree, branch, and the button for the remote. What they show is set by who knows it; each does its command. The lines between
// them make them wider and narrower; the first is one with the line beside the sidebar.
Item {
    id: toolbar

    readonly property alias repository: repositoryPart
    readonly property alias worktree: worktreePart
    readonly property alias branch: branchPart
    readonly property alias sync: syncPart
    // The button whose foldout is open.
    property Item opened: null

    // The repository stands over the sidebar and is as wide, always. How far the two can go is said by who knows the window.
    property real repositoryWidth: WindowFrame.sidebarWidth
    property real repositoryMax: Theme.sidebarMax
    // In a narrow window worktree and branch share what there is.
    readonly property real wanted: WindowFrame.branchWidth + (WindowFrame.worktreesShown ? WindowFrame.worktreeWidth : 0)
    readonly property real share: Math.min(1, Math.max(0, width - Theme.toolbarSync - repositoryWidth) / wanted)

    // A button of the toolbar was pressed, by a key or not.
    signal used(bool byKeyboard)
    // The open list goes. Its command would open it again if it is gone by the time it is heard.
    signal putAway()

    component Part: ToolbarButton {
        id: part

        required property string command
        readonly property var entry: Commands.entries[command]

        signal used(bool byKeyboard)

        enabled: entry.usable
        reason: entry.reason
        keys: entry.keys
        onClicked: {
            used(visualFocus)
            Commands.run(command)
        }
    }
    component Edge: SplitHandle {
        required property string pane
        required property Item part

        x: part.x + part.width - width / 2
        anchors { top: parent?.top; bottom: parent?.bottom }
        visible: part.visible
        minimum: Theme.toolbarPartMin
        maximum: Theme.toolbarPartMax
        onAsked: (size) => WindowFrame.setPane(pane, size)
    }

    implicitHeight: Theme.toolbarHeight + Theme.borderWidth

    Rectangle {
        anchors.fill: parent
        color: Theme.window
    }
    Row {
        height: Theme.toolbarHeight

        Part {
            id: repositoryPart

            objectName: "toolbarRepository"
            command: "repositories"
            width: toolbar.repositoryWidth
            glyph: "repository"
            caption: "Current repository"
            value: Repository.coming.length > 0 ? "Opening " + Repository.coming + "…" : Repository.shown ? Repository.name : "None"
            opens: true
            open: toolbar.opened === repositoryPart
            onUsed: (byKey) => toolbar.used(byKey)
        }
        Part {
            id: worktreePart

            objectName: "toolbarWorktree"
            command: "worktrees"
            visible: WindowFrame.worktreesShown
            width: Math.floor(WindowFrame.worktreeWidth * toolbar.share)
            glyph: "folder"
            caption: "Current worktree"
            value: CheckedOut.worktree
            opens: true
            open: toolbar.opened === worktreePart
            onUsed: (byKey) => toolbar.used(byKey)
        }
        Part {
            id: branchPart

            objectName: "toolbarBranch"
            command: "branches"
            width: Math.floor(WindowFrame.branchWidth * toolbar.share)
            glyph: "branch"
            caption: CheckedOut.caption
            value: CheckedOut.branch
            opens: true
            open: toolbar.opened === branchPart
            onUsed: (byKey) => toolbar.used(byKey)

            // Commits from the history. Held here they open the list of branches, where they are dropped on one; dropped here, the question is which.
            DropArea {
                id: picks

                // What is over it or was, until it is let go.
                property CommitBundle carried: null
                // While something is pulled, Esc in the list ends that as well, or the list would open again at once.
                readonly property bool listed: toolbar.opened === branchPart
                onListedChanged: if (!listed) carried?.cancel()

                objectName: "branchDrop"
                anchors.fill: parent
                keys: ["commits"]
                onEntered: (drag) => carried = drag.source as CommitBundle
                onDropped: (drop) => {
                    drop.accept()
                    const commits = (drop.source as CommitBundle)?.ids ?? ""
                    putListAway()
                    Repository.want("cherry-pick", commits)
                }

                // Only a drag can have opened it: nothing is pulled from under an open list.
                function putListAway() {
                    if (listed)
                        toolbar.putAway()
                }

                Timer {
                    interval: Theme.dragOpenPause
                    running: picks.containsDrag && !picks.listed && branchPart.enabled
                    onTriggered: {
                        toolbar.used(false)
                        Commands.run("branches")
                    }
                }
                Connections {
                    target: picks.carried

                    function onEnded() {
                        picks.carried = null
                        picks.putListAway()
                    }
                }

                Rectangle {
                    anchors.fill: parent
                    visible: picks.containsDrag
                    color: Theme.none
                    border.width: Theme.dropLine
                    border.color: Theme.accent
                }
            }
        }
        ToolbarButton {
            id: syncPart

            objectName: "toolbarSync"
            width: Theme.toolbarSync - (syncMore.visible ? syncMore.width : 0)
            glyph: "sync"
            actionFirst: true
            strong: RemoteButton.ahead > 0 || RemoteButton.behind > 0 || RemoteButton.kind === "push-tags"
            enabled: RemoteButton.usable
            value: RemoteButton.action
            caption: RemoteButton.below
            reason: RemoteButton.below
            ahead: RemoteButton.ahead
            behind: RemoteButton.behind
            running: RemoteButton.running
            progress: RemoteButton.progress
            onClicked: {
                toolbar.used(visualFocus)
                RemoteButton.press()
            }
        }
        IconButton {
            id: syncMore

            objectName: "toolbarSyncMore"
            anchors.verticalCenter: parent.verticalCenter
            visible: Repository.shown
            glyph: "chevron-down"
            text: RemoteButton.running ? "Stop, and other choices" : "Other choices for the remote"
            active: (syncChoices.item as Menu)?.visible ?? false
            onClicked: {
                syncChoices.active = true
                const choices = syncChoices.item as Menu
                choices.openAt(syncMore, 0, syncMore.height + Theme.space4, visualFocus)
            }
        }
    }
    // Built when it is first wanted.
    Loader {
        id: syncChoices

        active: false
        sourceComponent: Menu {
            objectName: "syncMenu"
            title: "Remote"

            MenuItem {
                objectName: "syncStop"
                text: "Stop"
                enabled: RemoteButton.running
                reason: "Nothing is running"
                onTriggered: RemoteButton.stop()
            }
            MenuSeparator {}
            CommandItem { command: "fetch" }
            CommandItem { command: "pull" }
            CommandItem { command: "push" }
            MenuItem {
                objectName: "syncForce"
                text: "Force push…"
                enabled: RemoteButton.canForce && !RemoteButton.running
                reason: "Nothing at the remote would be replaced"
                onTriggered: RemoteButton.forcePush()
            }
        }
    }
    Edge {
        objectName: "repositoryEdge"
        name: "Width of the repository and the sidebar"
        pane: "sidebar"
        part: repositoryPart
        size: toolbar.repositoryWidth
        minimum: Theme.sidebarMin
        maximum: toolbar.repositoryMax
        initial: Theme.sidebarWidth
    }
    Edge {
        objectName: "worktreeEdge"
        name: "Width of the worktree"
        pane: "worktree"
        part: worktreePart
        size: WindowFrame.worktreeWidth
        initial: Theme.toolbarWorktree
    }
    Edge {
        objectName: "branchEdge"
        name: "Width of the branch"
        pane: "branch"
        part: branchPart
        size: WindowFrame.branchWidth
        initial: Theme.toolbarBranch
    }
    Rectangle {
        anchors { left: parent.left; right: parent.right; bottom: parent.bottom }
        height: Theme.borderWidth
        color: Theme.border
    }

    Accessible.role: Accessible.ToolBar
    Accessible.name: "Repository, worktree and branch"
}
