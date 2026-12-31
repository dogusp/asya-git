import QtQuick
import AsyaForGit

// The window was to close while something writes. It lists what does, and the window closes by itself when all of it ended: well, or because it
// was stopped here. If something went wrong the window stays, with the dialog that says so.
Dialog {
    id: dialog

    property bool stopping: false

    // Nothing writes any more, and the window can close.
    signal finished()

    function ask() {
        if (visible)
            return
        stopping = false
        show(false)
        look()
    }
    function look() {
        if (!visible || !Shell.mayClose())
            return
        close()
        if (!Notices.hasProblem)
            finished()
    }

    title: stopping ? "Stopping…" : "Asya for Git closes when this is done"
    cancelButton: stay
    defaultButton: stay

    readonly property Connections news: Connections {
        target: Shell

        function onRunningChanged() {
            dialog.look()
        }
    }

    Column {
        width: parent.width
        spacing: Theme.space6

        Repeater {
            model: Shell.running.length

            delegate: Label {
                required property int index

                objectName: "stillRunning"
                width: parent?.width ?? 0
                weight: Theme.weightSemiBold
                text: Shell.running[index] ?? ""
                wrapMode: Text.Wrap
            }
        }
    }
    Label {
        width: parent.width
        tone: Label.Soft
        text: dialog.stopping ? "It ends in an orderly way, which can take a moment." : "You can wait, or stop it. Your changes and commits stay either way."
        wrapMode: Text.Wrap
    }

    buttons: [
        Button {
            objectName: "closeStop"
            text: "Stop and close"
            enabled: !dialog.stopping
            onClicked: {
                dialog.stopping = true
                stay.forceActiveFocus(Qt.TabFocusReason)
                Shell.stopRunning()
            }
        },
        Button {
            id: stay

            objectName: "closeStay"
            text: "Keep open"
            kind: Button.Primary
            onClicked: dialog.close()
        }
    ]
}
