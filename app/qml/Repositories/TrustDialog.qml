import QtQuick
import AsyaForGit

// Before something of a repository runs or is believed: what it is, and the user's word. The keyboard starts on Cancel. A folder of another user of
// this computer is the same question in other words.
Dialog {
    id: dialog

    // Every dialog that Rust asks for has it. What this one shows is in `Repository.question…`.
    property string start
    property bool agrees: false

    title: Repository.questionOfOwner ? "This folder belongs to somebody else" : "Do you trust this repository?"
    cancelButton: cancel
    initialFocusItem: cancel
    onClosed: Repository.answer(agrees)

    Label {
        objectName: "trustFolder"
        width: parent.width
        textStyle: Label.Mono
        text: Repository.questionFolder
        wrapMode: Text.WrapAnywhere
    }
    Label {
        objectName: "trustText"
        width: parent.width
        text: Repository.questionOfOwner
              ? "Another user of this computer owns it. What they put into it could run programs as you. If you trust it, Git notes that in your own settings, so it counts for every program that uses Git."
              : "Its settings or hooks start programs on your computer, or change who is believed. Trust it only if you know where it comes from."
        wrapMode: Text.Wrap
    }
    TextArea {
        objectName: "trustPrograms"
        width: parent.width
        visible: Repository.questionPrograms.length > 0
        name: "What it would start or change"
        mono: true
        readOnly: true
        text: Repository.questionPrograms.join("\n")
    }
    Label {
        width: parent.width
        visible: !Repository.questionOfOwner
        textStyle: Label.Md
        tone: Label.Muted
        text: "Your word counts for exactly these. If one of them changes, you are asked again."
        wrapMode: Text.Wrap
    }

    buttons: [
        Button {
            objectName: "trustTrust"
            text: "Trust it"
            onClicked: {
                dialog.agrees = true
                dialog.close()
            }
        },
        Button { id: cancel; objectName: "trustCancel"; kind: Button.Primary; text: "Cancel"; onClicked: dialog.close() }
    ]
}
