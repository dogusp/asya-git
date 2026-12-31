import QtQuick
import QtQuick.Window
import AsyaForGit

// The top of the window: our mark, the menus, the name, and the window's buttons. Dragging moves the window, a double click makes it
// large. On macOS the system has the menus and the buttons, and only their room is left free.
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
            gesturePolicy: TapHandler.DragThreshold
            onDoubleTapped: bar.toggleLarge()
        }
    }

    Row {
        id: start

        anchors { left: parent.left; leftMargin: Session.system === "macos" ? Theme.macButtons : Theme.space16; verticalCenter: parent.verticalCenter }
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

    Row {
        id: ends

        anchors { right: parent.right; rightMargin: Session.system === "windows" ? 0 : Theme.space8; top: parent.top }
        visible: bar.ownButtons

        WindowButton {
            objectName: "windowMinimise"
            glyph: "minus"
            text: "Minimise"
            onClicked: bar.Window.window?.showMinimized()
        }
        WindowButton {
            objectName: "windowMaximise"
            glyph: bar.large ? "window-restore" : "window-maximize"
            text: bar.large ? "Restore" : "Maximise"
            onClicked: bar.toggleLarge()
        }
        WindowButton {
            objectName: "windowClose"
            glyph: "close"
            text: "Close"
            closes: true
            onClicked: bar.closeRequested()
        }
    }

    Rectangle {
        anchors { left: parent.left; right: parent.right; bottom: parent.bottom }
        height: Theme.borderWidth
        color: Theme.border
    }

    Accessible.role: Accessible.TitleBar
    Accessible.name: title
}
