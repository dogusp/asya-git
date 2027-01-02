import QtQuick
import AsyaForGit

// A yes or no for SSH, or something only to be read or done, as touching a security key. That one goes by itself. The keyboard starts on the way out.
AskedDialog {
    id: dialog

    cancelButton: wayOut
    starts: wayOut

    buttons: [
        Button {
            objectName: "askedYes"
            visible: dialog.yesWords.length > 0
            enabled: dialog.settled
            text: dialog.yesWords
            onClicked: dialog.answer(() => {
                Asked.accept(dialog.start)
                return true
            })
        },
        Button { id: wayOut; objectName: "askedLeave"; kind: Button.Primary; enabled: dialog.settled; text: dialog.leaveWords; onClicked: dialog.leave() }
    ]
}
