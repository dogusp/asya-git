pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Templates as T
import AsyaForGit

// A dialog over the window. What it holds is its children, the buttons go in `buttons` with the wanted one last. Open it with
// `show`. Tab stays inside, Esc closes it with `rejected`, Enter presses `defaultButton` unless that deletes, and the keyboard goes
// back to where it was.
T.Dialog {
    id: control

    default property alias body: column.data
    property alias buttons: foot.data
    property int preferredWidth: Theme.dialogMiddle
    // Settings fill it to the edge.
    property bool bare: false
    // Pressed by Enter anywhere in it.
    property Button defaultButton: null
    // For a dialog that deletes, where the keyboard starts.
    property Button cancelButton: null
    // Where the keyboard starts otherwise; the default button when there is none.
    property Item initialFocusItem: null
    // What went wrong, over the buttons. What was typed stays.
    property string problem
    // Something runs that can't be left: no Esc and no ×.
    property bool locked: false
    // It is about the repository and worktree that are open, and goes when others are: `DialogPlace` closes it.
    property bool ofRepository: false
    readonly property bool deletes: defaultButton?.kind === Button.Danger

    readonly property PopupKeeper keeper: PopupKeeper {
        popup: control
        name: control.title
        role: Accessible.Dialog
    }

    signal said(string text)

    function show(byKeyboard: bool) {
        keeper.prepare(byKeyboard)
        open()
    }

    onProblemChanged: {
        if (problem.length === 0 || !visible)
            return
        foot.Accessible.announce(problem, Accessible.Assertive)
        said(problem)
    }

    parent: T.Overlay.overlay
    popupType: T.Popup.Item
    modal: true
    focus: true
    closePolicy: locked ? T.Popup.NoAutoClose : T.Popup.CloseOnEscape
    padding: 0
    margins: Theme.dialogMargin
    width: Math.min(preferredWidth, (parent?.width ?? preferredWidth) - 2 * Theme.dialogMargin)
    height: Math.min(implicitHeight, (parent?.height ?? implicitHeight) - 2 * Theme.dialogMargin)
    x: parent ? Math.round((parent.width - width) / 2) : 0
    y: parent ? Math.round((parent.height - height) / 2) : 0
    implicitHeight: implicitHeaderHeight + implicitContentHeight + implicitFooterHeight

    onOpened: {
        const wanted = deletes ? [cancelButton, closer] : [initialFocusItem, defaultButton, cancelButton, closer]
        const first = wanted.find(item => item && item.visible && item.enabled)
        if (first)
            keeper.give(first, keeper.reason)
    }

    header: Item {
        implicitHeight: Theme.dialogHeader

        Label {
            objectName: "dialogTitle"
            anchors { left: parent.left; leftMargin: Theme.space20; right: closer.left; rightMargin: Theme.space8; verticalCenter: parent.verticalCenter }
            textStyle: Label.Heading
            text: control.title
            elide: Text.ElideRight
            Accessible.role: Accessible.Heading
        }
        IconButton {
            id: closer

            objectName: "dialogClose"
            anchors { right: parent.right; rightMargin: Theme.space12; verticalCenter: parent.verticalCenter }
            glyph: "close"
            text: "Close"
            enabled: !control.locked
            onClicked: control.reject()
        }
        Rectangle {
            anchors { left: parent.left; right: parent.right; bottom: parent.bottom }
            height: Theme.borderWidth
            color: Theme.border
        }
    }

    contentItem: Flickable {
        id: flick

        readonly property real sides: control.bare ? 0 : Theme.space20
        readonly property real ends: control.bare ? 0 : Theme.space18

        // With large text or in a small window it scrolls, and what has the keyboard stays in sight.
        function showFocus() {
            const item = Window.activeFocusItem
            let inside = item
            while (inside && inside !== column)
                inside = inside.parent
            if (!inside || contentHeight <= height)
                return
            const top = item.mapToItem(column, 0, 0).y + ends
            contentY = Math.max(0, Math.min(contentHeight - height, contentY, top - Theme.space12))
            if (top + item.height + Theme.space12 > contentY + height)
                contentY = Math.min(contentHeight - height, top + Math.min(item.height, height - 2 * Theme.space12) + Theme.space12 - height)
        }

        implicitHeight: column.implicitHeight + 2 * ends
        contentWidth: width
        contentHeight: column.implicitHeight + 2 * ends
        boundsBehavior: Flickable.StopAtBounds
        acceptedButtons: Qt.NoButton
        clip: contentHeight > height

        T.ScrollBar.vertical: ScrollBar {}

        Column {
            id: column

            x: flick.sides
            y: flick.ends
            width: flick.width - 2 * flick.sides
            spacing: Theme.space14
        }

        Connections {
            target: flick.Window.window

            function onActiveFocusItemChanged() {
                if (control.visible)
                    flick.showFocus()
            }
        }

        // What reaches this was wanted by nothing in the dialog.
        Keys.onPressed: (event) => {
            if (event.key !== Qt.Key_Return && event.key !== Qt.Key_Enter)
                return
            event.accepted = true
            const button = control.defaultButton
            if (button?.enabled && button.visible && !control.deletes && !event.isAutoRepeat)
                button.click()
        }
    }

    footer: Item {
        implicitHeight: foot.children.length > 0 || control.problem.length > 0 ? feet.height + 2 * Theme.space14 + Theme.borderWidth : 0
        visible: implicitHeight > 0

        Rectangle {
            anchors { left: parent.left; right: parent.right; top: parent.top }
            height: Theme.borderWidth
            color: Theme.border
        }
        Column {
            id: feet

            anchors { left: parent.left; leftMargin: Theme.space20; right: parent.right; rightMargin: Theme.space20; verticalCenter: parent.verticalCenter }
            spacing: Theme.space12

            Note {
                id: trouble

                objectName: "dialogProblem"
                width: parent.width
                visible: control.problem.length > 0
                kind: Note.Problem
                text: control.problem
            }
            // From the right, and onto a second line when large words need it. The first in reading order stays the first.
            Flow {
                id: foot

                objectName: "dialogButtons"
                anchors.right: parent.right
                width: Math.min(parent.width, needed)
                readonly property real needed: {
                    let sum = 0
                    let shown = 0
                    for (const child of children) {
                        if (!child.visible)
                            continue
                        sum += child.implicitWidth
                        ++shown
                    }
                    return sum + Math.max(0, shown - 1) * spacing
                }
                spacing: Theme.space8
                Accessible.role: Accessible.Grouping
                Accessible.name: "Buttons"
            }
        }
    }

    background: FloatingSurface { large: true }

    T.Overlay.modal: Rectangle {
        color: Theme.scrim

        DropStop {}
    }
}
