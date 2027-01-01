import QtQuick
import AsyaForGit

// The editor or the terminal: one that was found, or a command of the user's own.
Column {
    id: setting

    // "editor" or "terminal".
    required property string kind
    required property string title

    function keep() {
        choice.setOwn(program.text, arguments_.text)
    }

    spacing: Theme.space10

    ProgramChoice {
        id: choice

        onShownChanged: {
            if (!program.input.activeFocus)
                program.text = choice.program
            if (!arguments_.input.activeFocus)
                arguments_.text = choice.arguments
        }
        Component.onCompleted: begin(setting.kind)
    }

    SelectField {
        objectName: setting.kind + "Choice"
        width: parent.width
        label: setting.title
        choices: choice.names.map(text => ({ text: text }))
        currentIndex: choice.current
        problem: choice.own ? "" : choice.problem
        onAsked: (index) => choice.choose(index)
    }
    TextField {
        id: program

        objectName: setting.kind + "Program"
        width: parent.width
        visible: choice.own
        label: "Program"
        note: "Its whole path"
        mono: true
        problem: choice.problem
        input.onEditingFinished: if (visible && text.length > 0) setting.keep()
    }
    TextField {
        id: arguments_

        objectName: setting.kind + "Arguments"
        width: parent.width
        visible: choice.own
        label: "Arguments"
        note: "%TARGET_PATH% stands for what is opened"
        mono: true
        input.onEditingFinished: if (visible && program.text.length > 0) setting.keep()
    }
}
