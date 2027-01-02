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
    // In a narrow window the rest of the toolbar keeps its room, and the sidebar goes along with the repository above it.
    readonly property real sidebarMax: Math.max(Theme.sidebarMin, Math.min(Theme.sidebarMax,
        width - Theme.toolbarSync - Theme.toolbarPartMin * (WindowFrame.worktreesShown ? 2 : 1)))
    readonly property real sidebarWidth: Math.min(WindowFrame.sidebarWidth, sidebarMax)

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

    // Takes folders and files of this computer that are dropped on the window, wherever, and says so while they hang over it. Nothing else is taken: no
    // text and no address of a browser. Commits that are dragged inside the window have other keys, so their targets never meet this one.
    //
    // In a Flatpak Qt asks the portal for the files (`application/vnd.portal.filetransfer`) and gives them here as it does everywhere else.
    component FolderDrop: DropArea {
        id: area

        property int corner: 0
        // What hangs over the window, and how many of it can be opened. It is kept, because some systems give it only once.
        property string list: ""
        property int count: 0
        // All of it is on another computer. It is taken only to say so: the words go on after the drop.
        property bool elsewhere: false
        readonly property bool held: count > 0 || elsewhere

        // Something came over the window that it has words for.
        signal arrived()
        // For a screen reader.
        signal said(string text)

        readonly property string title: elsewhere ? "This is on another computer"
            : count > 1 ? "Drop to add these to your repositories" : "Drop to open the repository"
        readonly property string hint: elsewhere ? "Choose it with File, Add local repository."
            : count > 1 ? "The first one opens." : "It goes into your list and stays where it is."

        // Never as a move: then whoever it comes from would delete it.
        function action(drag: var): int {
            return drag.supportedActions & Qt.CopyAction ? Qt.CopyAction : drag.supportedActions & Qt.LinkAction ? Qt.LinkAction : Qt.IgnoreAction
        }
        function answer(drag: var) {
            if (held)
                drag.accept(action(drag))
            else
                drag.accepted = false
        }
        function look(drag: var) {
            forget()
            if (action(drag) !== Qt.IgnoreAction) {
                list = drag.getDataAsString("text/uri-list")
                count = Shell.countDropped(list)
                elsewhere = Shell.isDroppedFromElsewhere(list)
            }
            answer(drag)
            if (!held)
                return
            arrived()
            said(title + ". " + hint)
        }
        function take(drop: var) {
            const taken = held ? list : ""
            answer(drop)
            forget()
            if (taken.length > 0)
                Shell.openDropped(taken)
        }
        function forget() {
            list = ""
            count = 0
            elsewhere = false
        }

        keys: ["text/uri-list"]
        onEntered: (drag) => look(drag)
        onPositionChanged: (drag) => answer(drag)
        onDropped: (drop) => take(drop)
        onExited: forget()
        // A dialog came up while it hung there.
        onEnabledChanged: if (!enabled) forget()

        Rectangle {
            objectName: "dropHint"
            anchors.fill: parent
            visible: area.held
            color: Theme.scrim
            radius: area.corner
            border.width: Theme.dropLine
            border.color: Theme.accent

            FloatingSurface {
                large: true
                anchors.centerIn: parent
                width: Math.min(words.implicitWidth + 2 * Theme.space32, parent.width - 2 * Theme.dialogMargin)
                height: words.implicitHeight + 2 * Theme.space24

                Column {
                    id: words

                    anchors.centerIn: parent
                    width: Math.min(implicitWidth, parent.width - 2 * Theme.space24)
                    spacing: Theme.space8

                    Icon {
                        anchors.horizontalCenter: parent.horizontalCenter
                        glyph: "folder"
                        size: Theme.iconToolbar
                        color: Theme.accent
                    }
                    Label {
                        objectName: "dropTitle"
                        anchors.horizontalCenter: parent.horizontalCenter
                        textStyle: Label.Heading
                        text: area.title
                    }
                    Label {
                        objectName: "dropText"
                        anchors.horizontalCenter: parent.horizontalCenter
                        tone: Label.Muted
                        text: area.hint
                    }
                }
            }
        }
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
        repositoryWidth: body.sidebarWidth
        repositoryMax: body.sidebarMax
        onUsed: (byKey) => body.byKeyboard = byKey
        onPutAway: foldoutsHere.current?.close()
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
        width: status === Loader.Ready ? body.sidebarWidth : 0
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
        size: body.sidebarWidth
        minimum: Theme.sidebarMin
        maximum: body.sidebarMax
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
    FailureDialog {
        id: failure

        objectName: "failureDialog"
    }
    QuestionDialog {
        id: question

        objectName: "questionDialog"
    }
    // Under a dialog nothing can be used, and nothing can be dropped.
    FolderDrop {
        objectName: "folderDrop"
        anchors.fill: parent
        corner: body.corner
        enabled: !dialogsHere.current && !closing.visible && !failure.visible && !question.visible
        onArrived: foldoutsHere.current?.close()
        onSaid: (text) => announcer.say(text, false)
    }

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
