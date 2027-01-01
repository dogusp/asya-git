import QtQuick
import QtQuick.Window
import QtQuick.Templates as T
import AsyaForGit

// Everything in the window: title bar with menus, toolbar, at most one banner, then sidebar and content; and over them foldouts and dialogs.
//
// A screen is a Component given to `sidebar` or `content`. One that a command opens stands in `foldouts` or `dialogs` under the command's name,
// and Rust gives that command `Handler::Window`.
FocusScope {
    id: body

    property Component sidebar: null
    property Component content: null
    property var foldouts: ({})
    property var dialogs: ({})
    // The welcome has no repository to show anything of.
    property bool toolbarShown: true
    // The round corners of a window that floats, and its line.
    property int corner: 0
    property bool framed: false

    readonly property alias toolbar: tools
    readonly property alias dialogPlace: dialogsHere
    readonly property alias foldoutPlace: foldoutsHere
    readonly property alias titleBar: title
    readonly property bool sidebarShown: side.status === Loader.Ready

    // The command that comes next was chosen by a key.
    property bool byKeyboard: false
    property bool wasMaximised: false

    // The window does this itself, and nothing here knew the command.
    signal commandAsked(string command)
    signal closeRequested()

    // The window was to close, but something writes.
    function askBeforeClosing() {
        closing.ask()
    }

    function toggleFullScreen() {
        const window = body.Window.window
        if (!window)
            return
        if (window.visibility !== Window.FullScreen) {
            wasMaximised = window.visibility === Window.Maximized
            window.showFullScreen()
        } else if (wasMaximised) {
            window.showMaximized()
        } else {
            window.showNormal()
        }
    }

    function buttonOf(command: string): Item {
        const button = command === "repositories" ? tools.repository : command === "worktrees" ? tools.worktree : tools.branch
        // A setting can hide the worktrees; their foldout then opens under the repository.
        return button.visible ? button : tools.repository
    }

    function run(command: string) {
        const byKey = byKeyboard || ((Window.activeFocusItem as T.Control)?.visualFocus ?? false)
        byKeyboard = false
        if (command === "full-screen")
            toggleFullScreen()
        else if (editTarget.run(command))
            return
        else if (command in foldouts)
            foldoutsHere.toggle(foldouts[command], buttonOf(command), byKey)
        else if (command in dialogs)
            dialogsHere.open(dialogs[command], {}, byKey)
        else
            commandAsked(command)
    }

    focus: true
    // Alt alone goes to the menus, wherever the keyboard is.
    Keys.onPressed: (event) => {
        event.accepted = false
        menus.keyPressed(event)
    }
    Keys.onReleased: (event) => {
        event.accepted = false
        menus.keyReleased(event)
    }

    onSidebarShownChanged: WindowFrame.reportSidebar(sidebarShown)

    Connections {
        target: Commands

        function onAsked(name) {
            body.run(name)
        }
    }
    Connections {
        target: Shell

        function onSaid(text, urgent) {
            announcer.say(text, urgent)
        }
        function onQuitAsked() {
            body.closeRequested()
        }
    }
    Connections {
        target: Repository

        // `dialogs` has it; its property `start` is what it begins with.
        function onWanted(dialog, text) {
            if (dialog in body.dialogs)
                dialogsHere.open(body.dialogs[dialog], { start: text }, false)
        }
    }

    // The grounds have the round corners. A screen that paints its own over one of the lower corners has to round it as well: `corner`.
    Rectangle {
        anchors { left: parent.left; top: tools.bottom; bottom: parent.bottom }
        width: body.sidebarShown ? side.width : 0
        color: Theme.window
        bottomLeftRadius: body.corner
    }
    Rectangle {
        anchors { left: side.right; right: parent.right; top: tools.bottom; bottom: parent.bottom }
        color: Theme.pane
        bottomLeftRadius: body.sidebarShown ? 0 : body.corner
        bottomRightRadius: body.corner
    }

    TitleBar {
        id: title

        objectName: "titleBar"
        anchors { left: parent.left; right: parent.right; top: parent.top }
        topLeftRadius: body.corner
        topRightRadius: body.corner
        onCloseRequested: body.closeRequested()

        MainMenu {
            id: menus

            objectName: "mainMenu"
            // What is chosen there was not chosen by the keys of a command.
            onEngagedChanged: body.byKeyboard = false
        }
    }
    Toolbar {
        id: tools

        objectName: "toolbar"
        anchors { left: parent.left; right: parent.right; top: title.bottom }
        visible: body.toolbarShown
        height: visible ? implicitHeight : 0
        opened: foldoutsHere.button
        onUsed: (byKey) => body.byKeyboard = byKey
    }
    BannerPlace {
        id: banner

        objectName: "bannerPlace"
        anchors { left: parent.left; right: parent.right; top: tools.bottom }
    }
    Loader {
        id: side

        objectName: "sidebarPlace"
        anchors { left: parent.left; top: banner.bottom; bottom: parent.bottom }
        width: status === Loader.Ready ? WindowFrame.sidebarWidth : 0
        sourceComponent: body.sidebar
    }
    Loader {
        id: main

        objectName: "contentPlace"
        anchors { left: side.right; right: parent.right; top: banner.bottom; bottom: parent.bottom }
        sourceComponent: body.content
    }
    SplitHandle {
        objectName: "sidebarEdge"
        x: side.width - width / 2
        anchors { top: banner.bottom; bottom: parent.bottom }
        visible: body.sidebarShown
        name: "Width of the sidebar"
        size: WindowFrame.sidebarWidth
        minimum: Theme.sidebarMin
        maximum: Theme.sidebarMax
        initial: Theme.sidebarWidth
        onAsked: (size) => WindowFrame.setPane("sidebar", size)
    }
    Rectangle {
        objectName: "frameLine"
        anchors.fill: parent
        visible: body.framed
        color: Theme.none
        radius: body.corner
        border.width: Theme.borderWidth
        border.color: Theme.borderStrong
    }

    FoldoutPlace { id: foldoutsHere }
    DialogPlace { id: dialogsHere }
    CloseDialog {
        id: closing

        objectName: "closeDialog"
    }
    // Not in the dialog, where `body` is what it holds.
    Connections {
        target: closing

        function onFinished() {
            body.closeRequested()
        }
    }
    FailureDialog { objectName: "failureDialog" }
    QuestionDialog { objectName: "questionDialog" }

    CommandShortcuts {
        objectName: "commandShortcuts"
        onUsed: body.byKeyboard = true
    }
    EditTarget {
        id: editTarget

        objectName: "editTarget"
        held: menus.engaged
    }
    FocusParts {
        objectName: "focusParts"
        // Under an open foldout nothing but the toolbar can be used.
        parts: foldoutsHere.part ? [tools, foldoutsHere.part] : [tools, banner, side, main]
    }
    Announcer {
        id: announcer

        objectName: "announcer"
    }
}
