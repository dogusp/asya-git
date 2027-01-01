pragma ComponentBehavior: Bound

import QtQuick
import AsyaForGit

// What the user has to decide before something goes on. Every screen asks through `questions.rs`; the next question is shown when this one is
// answered. What is asked stays as it was while it is read, and the answer names its number.
Dialog {
    id: dialog

    // The question that is shown, as it was when it was opened.
    property int number: 0
    property string text
    property list<string> lines: []
    property list<string> ways: []
    property string leaveWords
    // Which ways delete: the first is the lowest bit.
    property int deleting: 0
    property bool canStopAsking: false
    // The way that was chosen, or -1.
    property int way: -1

    function look() {
        if (visible) {
            // It makes no sense any more: another repository is open.
            if (Questions.number !== number)
                close()
            return
        }
        if (Questions.number === 0)
            return
        number = Questions.number
        title = Questions.title
        text = Questions.text
        lines = Questions.lines
        ways = Questions.ways
        leaveWords = Questions.leave
        deleting = Questions.deleting
        canStopAsking = Questions.canStopAsking
        never.checkState = CheckBox.Off
        way = -1
        show(false)
    }

    defaultButton: (answers.count > 0 ? answers.itemAt(answers.count - 1) as Button : null) ?? leave
    cancelButton: leave
    onClosed: {
        const answered = number
        number = 0
        Questions.answer(answered, way, never.checkState === CheckBox.On)
        // One that came while this was open.
        Qt.callLater(dialog.look)
    }
    Component.onCompleted: look()

    readonly property Connections news: Connections {
        target: Questions

        function onShownChanged() {
            dialog.look()
        }
    }

    Label {
        objectName: "questionText"
        width: parent.width
        text: dialog.text
        wrapMode: Text.Wrap
    }
    Column {
        width: parent.width
        visible: dialog.lines.length > 0
        spacing: Theme.space2

        Repeater {
            model: dialog.lines

            delegate: Label {
                required property string modelData
                required property int index

                objectName: "questionLine" + index
                width: parent?.width ?? 0
                text: modelData
                textStyle: Label.Md
                elide: Text.ElideMiddle
            }
        }
    }
    CheckBox {
        id: never

        objectName: "questionNever"
        visible: dialog.canStopAsking
        text: "Don't ask again"
        onAsked: (on) => checkState = on ? CheckBox.On : CheckBox.Off
    }

    buttons: [
        Button {
            id: leave

            objectName: "questionLeave"
            text: dialog.leaveWords
            kind: answers.count > 0 ? Button.Ordinary : Button.Primary
            onClicked: dialog.close()
        },
        Repeater {
            id: answers

            // It takes no room among the buttons itself.
            visible: false
            // The wanted one is the last.
            model: dialog.ways.length

            delegate: Button {
                required property int index
                readonly property int number: dialog.ways.length - 1 - index

                objectName: "questionWay" + number
                text: dialog.ways[number] ?? ""
                kind: (dialog.deleting >> number) & 1 ? Button.Danger : number > 0 ? Button.Ordinary : Button.Primary
                onClicked: {
                    dialog.way = number
                    dialog.close()
                }
            }
        }
    ]
}
