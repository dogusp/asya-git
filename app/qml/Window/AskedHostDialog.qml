import QtQuick
import AsyaForGit

// An SSH server whose key this computer does not know: the fingerprint to compare, before anything goes there. The keyboard starts on Cancel.
AskedDialog {
    id: dialog

    property string keyKind
    property string fingerprint
    property string details
    property bool detailed: false

    preferredWidth: Theme.dialogWide
    cancelButton: cancel
    starts: cancel
    Component.onCompleted: {
        if (Asked.number !== start)
            return
        keyKind = Asked.keyKind
        fingerprint = Asked.fingerprint
        details = Asked.details
    }

    Row {
        width: parent.width
        spacing: Theme.space8

        // All of it is seen, also with large text: nobody compares what is cut off.
        TextArea {
            objectName: "askedFingerprint"
            width: parent.width - copy.width - parent.spacing
            lines: 2
            label: "Fingerprint of its " + dialog.keyKind + " key"
            mono: true
            readOnly: true
            text: dialog.fingerprint
        }
        Button {
            id: copy

            objectName: "askedCopy"
            anchors.bottom: parent.bottom
            text: copied.running ? "Copied" : "Copy"
            Accessible.name: copied.running ? "Copied" : "Copy the fingerprint"
            onClicked: {
                Shell.copy(dialog.fingerprint)
                copied.restart()
            }

            Timer { id: copied; interval: 2000 }
        }
    }
    Label {
        width: parent.width
        textStyle: Label.Md
        tone: Label.Muted
        text: "If you connect, SSH notes the key and does not ask again. If it ever changes, the connection is refused."
        wrapMode: Text.Wrap
    }
    LinkButton {
        objectName: "askedMore"
        visible: dialog.details.length > 0
        text: dialog.detailed ? "Hide details" : "Details"
        onClicked: dialog.detailed = !dialog.detailed
        Accessible.expandable: true
        Accessible.expanded: dialog.detailed
    }
    TextArea {
        objectName: "askedDetails"
        width: parent.width
        visible: dialog.detailed
        name: "Details"
        mono: true
        readOnly: true
        text: dialog.details
    }

    buttons: [
        Button {
            objectName: "askedYes"
            enabled: dialog.settled
            text: dialog.yesWords
            onClicked: dialog.answer(() => {
                Asked.accept(dialog.start)
                return true
            })
        },
        Button { id: cancel; objectName: "askedLeave"; kind: Button.Primary; enabled: dialog.settled; text: dialog.leaveWords; onClicked: dialog.leave() }
    ]
}
