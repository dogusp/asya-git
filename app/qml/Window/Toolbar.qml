import QtQuick
import AsyaForGit

// Repository, worktree, branch, and the button for the remote. What they show is set by who knows it; each does its command. The lines between
// them make them wider and narrower.
Item {
    id: toolbar

    readonly property alias repository: repositoryPart
    readonly property alias worktree: worktreePart
    readonly property alias branch: branchPart
    readonly property alias sync: syncPart
    // The button whose foldout is open.
    property Item opened: null

    // In a narrow window the first three share what there is.
    readonly property real wanted: WindowFrame.repositoryWidth + WindowFrame.branchWidth + (WindowFrame.worktreesShown ? WindowFrame.worktreeWidth : 0)
    readonly property real share: Math.min(1, Math.max(0, width - Theme.toolbarSync) / wanted)

    // A button of the toolbar was pressed, by a key or not.
    signal used(bool byKeyboard)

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
            width: Math.floor(WindowFrame.repositoryWidth * toolbar.share)
            glyph: "repository"
            caption: "Current repository"
            value: "None"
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
            value: "None"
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
            caption: "Current branch"
            value: "None"
            opens: true
            open: toolbar.opened === branchPart
            onUsed: (byKey) => toolbar.used(byKey)
        }
        Part {
            id: syncPart

            objectName: "toolbarSync"
            command: "fetch"
            width: Theme.toolbarSync
            glyph: "sync"
            actionFirst: true
            value: "Fetch"
            caption: "No repository is open"
            onUsed: (byKey) => toolbar.used(byKey)
        }
    }
    Edge {
        objectName: "repositoryEdge"
        name: "Width of the repository"
        pane: "repository"
        part: repositoryPart
        size: WindowFrame.repositoryWidth
        initial: Theme.toolbarRepository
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
