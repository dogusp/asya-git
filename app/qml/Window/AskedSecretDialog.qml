import QtQuick
import AsyaForGit

// What SSH needs typed: the passphrase of a key, the PIN of a security key, a password at the user's own server, the answer to a server's question.
// Where the answer can go to a server the keyboard starts on Cancel, so that nothing is typed there by accident. The field is always hidden, and empty
// as soon as the answer is given or the dialog closes. Nothing here ever asks for a token.
AskedDialog {
    id: dialog

    property string fieldWords
    property bool canRemember: false
    property bool needsText: true
    property bool startsInField: false

    defaultButton: send
    cancelButton: cancel
    starts: startsInField ? typed : cancel
    onClosed: typed.text = ""
    Component.onCompleted: {
        if (Asked.number !== start)
            return
        fieldWords = Asked.field
        canRemember = Asked.canRemember
        needsText = Asked.needsText
        startsInField = Asked.startsInField
        typed.problem = Asked.problem
    }

    TextField {
        id: typed

        objectName: "askedField"
        width: parent.width
        label: dialog.fieldWords
        secret: true
        onEdited: problem = ""
    }
    CheckBox {
        id: remember

        objectName: "askedRemember"
        width: parent.width
        visible: dialog.canRemember
        text: "Remember it"
        note: "In the password store of your system, for this key alone."
        onAsked: (on) => checkState = on ? CheckBox.On : CheckBox.Off
    }

    buttons: [
        Button { id: cancel; objectName: "askedLeave"; enabled: dialog.settled; text: dialog.leaveWords; onClicked: dialog.leave() },
        Button {
            id: send

            objectName: "askedYes"
            kind: Button.Primary
            enabled: dialog.settled && (!dialog.needsText || typed.text.length > 0)
            reason: dialog.settled ? "Type it first" : ""
            text: dialog.yesWords
            onClicked: dialog.answer(() => {
                const taken = Asked.giveText(dialog.start, typed.text, dialog.canRemember && remember.checkState === CheckBox.On)
                if (!taken) {
                    typed.problem = "This is longer than SSH can take."
                    // The button that was pressed has the keyboard.
                    keeper.give(typed, keeper.reason)
                }
                return taken
            })
        }
    ]
}
