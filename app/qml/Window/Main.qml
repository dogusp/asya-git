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

    objectName: "mainWindow"
    title: "Asya for Git"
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
        if (WindowFrame.placed) {
            x = WindowFrame.openLeft
            y = WindowFrame.openTop
        }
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

        // Screens of an open repository come beside these.
        toolbarShown: Repository.page !== "welcome"
        content: Repository.page === "welcome" ? welcomePage : Repository.page === "repository" ? null : startPage
        foldouts: ({
            "repositories": repositoriesFoldout
        })
        dialogs: ({
            "add-repository": addDialog,
            "clone-repository": cloneDialog,
            "locate-repository": locateDialog,
            "new-repository": createDialog,
            "publish-repository": publishDialog,
            "remove-repository": removeDialog,
            "rename-repository": renameDialog,
            "sign-in": signInDialog,
            "sign-in-again": signInDialog,
            "trust-repository": trustDialog
        })
    }

    Component { id: welcomePage; Welcome {} }
    Component { id: startPage; GettingStarted {} }
    Component { id: repositoriesFoldout; RepositoriesFoldout {} }
    Component { id: addDialog; AddDialog {} }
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
