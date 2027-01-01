pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Window
import AsyaForGit

// The top of the window: our mark, the menus, the name, and the window's buttons, which stand where the desktop has them. Dragging moves the
// window, a double click does what the desktop says, a right click opens the desktop's menu for the window. On macOS the system has the
// menus and the buttons, and only their room is left free.
Rectangle {
    id: bar

    property string title: "Asya for Git"
    // The MenuBar.
    default property alias menus: slot.data
    // False when the system draws the frame.
    property bool ownButtons: Session.system !== "macos"

    readonly property bool large: Window.visibility === Window.Maximized || Window.visibility === Window.FullScreen

    // The window closes only when its owner lets it: something may still be running.
    signal closeRequested()

    function toggleLarge() {
        const window = bar.Window.window
        if (!window)
            return
        if (large)
            window.showNormal()
        else
            window.showMaximized()
    }

    function doubleClicked(left: real, top: real) {
        const wanted = WindowFrame.doubleClick()
        if (wanted === "maximise")
            toggleLarge()
        else if (wanted === "minimise")
            bar.Window.window?.showMinimized()
        else if (wanted === "menu")
            openMenu(left, top)
    }

    // At a point of the bar.
    function openMenu(left: real, top: real) {
        const at = bar.mapToItem(null, left, top)
        WindowFrame.showMenu(Math.round(at.x), Math.round(at.y))
    }

    function press(name: string) {
        if (name === "close")
            closeRequested()
        else if (name === "maximise")
            toggleLarge()
        else
            bar.Window.window?.showMinimized()
    }

    component Buttons: Row {
        id: side

        property list<string> names
        // The window fills the screen.
        property bool large: false

        signal pressed(string name)

        Repeater {
            model: side.names

            delegate: WindowButton {
                id: button

                required property string modelData
                readonly property bool sizes: modelData === "maximise"

                objectName: closes ? "windowClose" : sizes ? "windowMaximise" : "windowMinimise"
                closes: modelData === "close"
                systemOver: sizes && WindowFrame.maximiseOver
                systemDown: sizes && WindowFrame.maximiseDown
                glyph: closes ? "close" : !sizes ? "minus" : side.large ? "window-restore" : "window-maximize"
                text: closes ? "Close" : !sizes ? "Minimise" : side.large ? "Restore" : "Maximise"
                onClicked: side.pressed(button.modelData)
            }
        }
    }

    implicitWidth: Theme.windowWidth
    implicitHeight: Theme.titleArea
    color: Theme.window

    // Under the menus and buttons, which take their own clicks.
    Item {
        anchors.fill: parent

        DragHandler {
            target: null
            onActiveChanged: if (active) bar.Window.window?.startSystemMove()
        }
        TapHandler {
            objectName: "titleTaps"
            gesturePolicy: TapHandler.DragThreshold
            onDoubleTapped: (point) => bar.doubleClicked(point.position.x, point.position.y)
        }
        TapHandler {
            objectName: "titleMenuHandler"
            acceptedButtons: Qt.RightButton
            onTapped: (point) => bar.openMenu(point.position.x, point.position.y)
        }
    }

    Buttons {
        id: begins

        anchors { left: parent.left; leftMargin: Theme.space8; top: parent.top }
        visible: bar.ownButtons && names.length > 0
        names: WindowFrame.buttonsLeft
        large: bar.large
        onPressed: (name) => bar.press(name)
    }

    Row {
        id: start

        readonly property real room: Session.system !== "macos" ? 0 : WindowFrame.macRoom < 0 ? Theme.macButtons : WindowFrame.macRoom + Theme.space8

        anchors { left: parent.left; leftMargin: Math.max(Theme.space16, room, begins.visible ? begins.x + begins.width + Theme.space8 : 0); verticalCenter: parent.verticalCenter }
        spacing: Theme.space8

        Icon {
            objectName: "appMark"
            anchors.verticalCenter: parent.verticalCenter
            visible: Session.system !== "macos"
            glyph: "branch"
            size: Theme.iconToolbar
            color: Theme.accent
        }
        Item {
            id: slot

            anchors.verticalCenter: parent.verticalCenter
            width: childrenRect.width
            height: childrenRect.height
        }
    }

    // In the middle of the window, or of what the menus leave.
    Label {
        id: name

        readonly property real from: start.x + start.width + Theme.space12
        readonly property real to: (ends.visible ? ends.x : bar.width) - Theme.space12

        objectName: "windowTitle"
        anchors.verticalCenter: parent.verticalCenter
        width: Math.min(implicitWidth, Math.max(0, to - from))
        x: Math.max(from, Math.min(to - width, Math.round((bar.width - width) / 2)))
        textStyle: Label.Md
        tone: Label.Muted
        text: bar.title
        elide: Text.ElideMiddle
    }

    Buttons {
        id: ends

        anchors { right: parent.right; rightMargin: Session.system === "windows" ? 0 : Theme.space8; top: parent.top }
        visible: bar.ownButtons && names.length > 0
        names: WindowFrame.buttonsRight
        large: bar.large
        onPressed: (name) => bar.press(name)
    }

    Rectangle {
        anchors { left: parent.left; right: parent.right; bottom: parent.bottom }
        height: Theme.borderWidth
        color: Theme.border
    }

    Accessible.role: Accessible.TitleBar
    Accessible.name: title
}
