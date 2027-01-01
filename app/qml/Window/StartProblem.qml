import QtQuick
import QtQuick.Window
import AsyaForGit

// Why the app could not start. A window with the system's own frame, as little as possible of ours can go wrong in it.
Window {
    id: window

    title: "Asya for Git"
    width: Theme.dialogMiddle
    height: Math.max(whole.implicitHeight + 2 * Theme.space24, Theme.space40)
    minimumWidth: Theme.dialogNarrow
    visible: true
    color: Theme.window

    Column {
        id: whole

        anchors { left: parent.left; right: parent.right; top: parent.top; margins: Theme.space24 }
        spacing: Theme.space20

        Label {
            objectName: "startProblem"
            width: parent.width
            text: Shell.problem
            wrapMode: Text.Wrap
            Accessible.role: Accessible.AlertMessage
        }
        Row {
            anchors.right: parent.right
            spacing: Theme.space8

            Button {
                text: "Copy"
                onClicked: Shell.copy(Shell.problem)
            }
            Button {
                objectName: "startClose"
                text: "Close"
                kind: Button.Primary
                focus: true
                onClicked: window.close()
            }
        }
    }

    Shortcut {
        sequences: [StandardKey.Cancel]
        onActivated: window.close()
    }
}
