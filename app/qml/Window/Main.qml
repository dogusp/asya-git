pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Window
import AsyaForGit

// The window. On Linux and Windows it has no frame of the system and draws its own; on macOS the system's title bar lies see-through over ours,
// with its three buttons. What is in it is WindowBody's.
Window {
    id: window

    readonly property bool large: visibility === Window.Maximized || visibility === Window.FullScreen
    // What fills the screen has neither a line nor corners.
    readonly property bool framed: Session.system !== "macos" && !large
    readonly property int corner: framed && WindowFrame.blends ? Theme.radiusFloating : 0

    function remember() {
        if (!visible || visibility === Window.Minimized || visibility === Window.Hidden)
            return
        WindowFrame.remember(x, y, width, height, visibility === Window.Maximized, visibility === Window.FullScreen)
    }

    // Where Windows 11 finds our maximise button. Its snap layouts open over it.
    function placeMaximise() {
        const button = Session.system === "windows" ? findButton(body.titleBar) : null
        if (!button) {
            WindowFrame.placeMaximiseButton(0, 0, 0, 0)
            return
        }
        const at = button.mapToItem(null, 0, 0)
        WindowFrame.placeMaximiseButton(at.x, at.y, button.width, button.height)
    }
    function findButton(item: Item): Item {
        if (item.objectName === "windowMaximise")
            return item.visible ? item : null
        for (const child of item.children) {
            const found = findButton(child)
            if (found)
                return found
        }
        return null
    }

    // The tab of the sidebar, which the content goes with: "changes" or "history".
    property string tab: "changes"
    // The branch to compare with is to be chosen, as soon as the history is there.
    property bool compareWanted: false

    objectName: "mainWindow"
    title: "Asya for Git"
    // Its corner comes with its making (`first_properties` in app/src/bridge/frame.rs).
    width: WindowFrame.openWidth
    height: WindowFrame.openHeight
    minimumWidth: Math.min(Theme.windowMinWidth, WindowFrame.openWidth)
    minimumHeight: Math.min(Theme.windowMinHeight, WindowFrame.openHeight)
    flags: Session.system === "macos" ? Qt.Window | Qt.ExpandedClientAreaHint | Qt.NoTitleBarBackgroundHint
         : Session.system === "windows" ? Qt.Window | Qt.FramelessWindowHint | Qt.WindowSystemMenuHint | Qt.WindowMinMaxButtonsHint | Qt.WindowCloseButtonHint
         : Qt.Window | Qt.FramelessWindowHint
    // See-through behind the round corners; what is in the window covers all else.
    color: WindowFrame.blends ? Theme.none : Theme.window

    Component.onCompleted: {
        body.wasMaximised = WindowFrame.opensMaximised
        if (WindowFrame.opensFullScreen)
            showFullScreen()
        else if (WindowFrame.opensMaximised)
            showMaximized()
        else
            show()
    }
    // While nobody looks, nothing is looked at now and then. A window under others still counts: no system says that reliably.
    readonly property bool seen: visible && visibility !== Window.Minimized
    onSeenChanged: Repository.setSeen(seen)
    // News of pull requests are notifications of the system unless the user works in this very window.
    onActiveChanged: Repository.setActive(active)
    onVisibilityChanged: {
        if (visible)
            WindowFrame.dress()
        settled.restart()
    }
    onXChanged: settled.restart()
    onYChanged: settled.restart()
    onWidthChanged: settled.restart()
    onHeightChanged: settled.restart()
    onClosing: (close) => {
        remember()
        if (Shell.mayClose())
            return
        close.accepted = false
        // It may be asked for from outside, by the desktop or the end of the session.
        if (visibility === Window.Minimized)
            showNormal()
        requestActivate()
        body.askBeforeClosing()
    }

    Timer {
        id: settled

        // While it is pulled at, it changes with every frame.
        interval: 300
        onTriggered: {
            window.remember()
            window.placeMaximise()
        }
    }
    Connections {
        target: WindowFrame

        function onMaximiseClicked() {
            body.titleBar.toggleLarge()
        }
    }
    // SSH or Git waits for an answer. Nobody sees its dialog in a window that lies under others, so the desktop marks the window until it is used.
    Connections {
        target: Asked

        function onShownChanged() {
            if (Asked.number.length > 0 && !window.active)
                window.alert(0)
        }
    }
    Connections {
        target: Theme

        function onTextScaleChanged() {
            settled.restart()
        }
    }

    WindowBody {
        id: body

        objectName: "windowBody"
        anchors.fill: parent
        corner: window.corner
        // Windows 11 draws a line of its own along the corners it rounds.
        framed: window.framed && !WindowFrame.roundedBySystem
        onCloseRequested: window.close()
        onCommandAsked: (command) => {
            // What these are about stands in the tab "Changes".
            if (["changes", "filter-changes", "go-to-summary", "stashed-changes"].includes(command))
                window.tab = "changes"
            else if (["history", "compare-to-branch"].includes(command))
                window.tab = "history"
            if (command === "compare-to-branch")
                window.compareWanted = true
        }

        toolbarShown: Repository.page !== "welcome"
        sidebar: Repository.page === "repository" ? repositorySidebar : null
        content: Repository.page === "welcome" ? welcomePage : Repository.page === "repository" ? repositoryPage : startPage
        foldouts: ({
            "branches": branchesFoldout,
            "repositories": repositoriesFoldout,
            "worktrees": worktreesFoldout
        })
        dialogs: ({
            "about": aboutDialog,
            "add-repository": addDialog,
            "asked-host": askedHostDialog,
            "asked-secret": askedSecretDialog,
            "asked-text": askedTextDialog,
            "cherry-pick": cherryPickDialog,
            "bring-back": bringBackDialog,
            "checks": checksDialog,
            "clone-repository": cloneDialog,
            "create-tag": tagDialog,
            "fork-repository": forkDialog,
            "commit-message": commitMessageDialog,
            "locate-repository": locateDialog,
            "lock-worktree": lockDialog,
            "merge": mergeDialog,
            "move-worktree": moveDialog,
            "open-other-editor": editorDialog,
            "preview-pull-request": previewDialog,
            "shortcuts": shortcutsDialog,
            "new-branch": newBranchDialog,
            "new-repository": createDialog,
            "new-worktree": worktreeDialog,
            "publish-repository": publishDialog,
            "rebase": rebaseDialog,
            "remove-repository": removeDialog,
            "rename-branch": renameBranchDialog,
            "set-identity": identityDialog,
            "rename-repository": renameDialog,
            "repository-settings": repositorySettingsDialog,
            "settings": settingsDialog,
            "sign-in": signInDialog,
            "sign-in-again": signInDialog,
            "solve-conflicts": solveDialog,
            "squash-and-merge": squashDialog,
            "trust-repository": trustDialog
        })
    }

    Component { id: welcomePage; Welcome {} }
    Component { id: startPage; GettingStarted {} }
    Component { id: repositorySidebar; RepositorySidebar { tab: window.tab; history: historyPane; onAsked: (tab) => window.tab = tab } }
    Component { id: repositoryPage; RepositoryPage { tab: window.tab; history: commitView; corner: window.corner } }
    Component { id: historyPane; HistoryPane { compareWanted: window.compareWanted; onCompareTaken: window.compareWanted = false } }
    Component { id: commitView; CommitView { corner: window.corner } }
    Component { id: identityDialog; IdentityDialog {} }
    Component { id: repositoriesFoldout; RepositoriesFoldout { corner: window.corner } }
    Component { id: branchesFoldout; BranchesFoldout {} }
    Component { id: worktreesFoldout; WorktreesFoldout {} }
    Component { id: newBranchDialog; BranchDialog {} }
    Component { id: renameBranchDialog; BranchDialog { renames: true } }
    Component { id: worktreeDialog; WorktreeDialog {} }
    Component { id: moveDialog; WorktreeDialog { moves: true } }
    Component { id: mergeDialog; JoinDialog { how: "merge" } }
    Component { id: squashDialog; JoinDialog { how: "squash" } }
    Component { id: rebaseDialog; JoinDialog { how: "rebase" } }
    Component { id: solveDialog; SolveDialog {} }
    Component { id: previewDialog; PreviewDialog {} }
    Component { id: editorDialog; EditorDialog {} }
    Component { id: shortcutsDialog; ShortcutsDialog {} }
    Component { id: bringBackDialog; BringBackDialog {} }
    Component { id: checksDialog; ChecksDialog {} }
    Component { id: lockDialog; LockDialog {} }
    Component { id: tagDialog; TagDialog {} }
    Component { id: forkDialog; ForkDialog {} }
    Component { id: aboutDialog; AboutDialog {} }
    Component { id: settingsDialog; SettingsDialog {} }
    Component { id: repositorySettingsDialog; RepositorySettingsDialog {} }
    Component { id: addDialog; AddDialog {} }
    Component { id: askedHostDialog; AskedHostDialog {} }
    Component { id: askedSecretDialog; AskedSecretDialog {} }
    Component { id: askedTextDialog; AskedTextDialog {} }
    Component { id: cherryPickDialog; CherryPickDialog {} }
    Component { id: commitMessageDialog; CommitMessageDialog {} }
    Component { id: cloneDialog; CloneDialog {} }
    Component { id: createDialog; CreateDialog {} }
    Component { id: locateDialog; LocateDialog {} }
    Component { id: publishDialog; PublishDialog {} }
    Component { id: removeDialog; RemoveDialog {} }
    Component { id: renameDialog; RenameDialog {} }
    Component { id: signInDialog; SignInDialog {} }
    Component { id: trustDialog; TrustDialog {} }

    ResizeBand {
        anchors.fill: parent
        visible: window.framed
    }
}
