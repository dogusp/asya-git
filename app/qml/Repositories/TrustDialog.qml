import QtQuick
import AsyaForGit

// Before something of a repository runs or is believed: what it is, and the user's word. The keyboard starts on Cancel. A folder of another user of
// this computer is the same question in other words.
Dialog {
    id: dialog

    // The number of the question. Another one can be asked while this is read, so it keeps what it shows, and the answer names the number.
    property string start
    readonly property int number: Number(start)
    property bool agrees: false
    property bool ofOwner: false
    property string folder
    property list<string> programs: []

    function leaveIfOver() {
        if (Repository.question !== number)
            close()
    }

    title: ofOwner ? "This folder belongs to somebody else" : "Do you trust this repository?"
    cancelButton: cancel
    initialFocusItem: cancel
    onClosed: Repository.answer(number, agrees)
    Component.onCompleted: {
        if (Repository.question !== number)
            return
        ofOwner = Repository.questionOfOwner
        folder = Repository.questionFolder
        programs = Repository.questionPrograms
    }
    onOpened: leaveIfOver()

    readonly property Connections news: Connections {
        target: Repository

        function onShownChanged() {
            dialog.leaveIfOver()
        }
    }

    Label {
        objectName: "trustFolder"
        width: parent.width
        textStyle: Label.Mono
        text: dialog.folder
        wrapMode: Text.WrapAnywhere
    }
    Label {
        objectName: "trustText"
        width: parent.width
        text: dialog.ofOwner
              ? "Another user of this computer owns it. What they put into it could run programs as you. If you trust it, Git notes that in your own settings, so it counts for every program that uses Git."
              : "Its settings or hooks start programs on your computer, or change who is believed. Trust it only if you know where it comes from."
        wrapMode: Text.Wrap
    }
    TextArea {
        objectName: "trustPrograms"
        width: parent.width
        visible: dialog.programs.length > 0
        name: "What it would start or change"
        mono: true
        readOnly: true
        // An empty line between them: a long one is broken, and its rest must not look like the next. No value can bring an empty line itself.
        text: dialog.programs.join("\n\n")
    }
    Label {
        width: parent.width
        visible: !dialog.ofOwner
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
