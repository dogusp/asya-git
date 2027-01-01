import QtQuick
import AsyaForGit

// The editor or the terminal: one that was found, or a command of the user's own.
Column {
    id: setting

    // "editor" or "terminal".
    required property string kind
    required property string title
    readonly property alias program: choice

    function keep() {
        if (choice.own && programField.text.trim().length > 0)
            choice.setOwn(programField.text, argumentsField.text)
    }

    objectName: kind + "Setting"
    spacing: Theme.space10

    ProgramChoice {
        id: choice

        onShownChanged: {
            if (!programField.input.activeFocus)
                programField.text = choice.program
            if (!argumentsField.input.activeFocus)
                argumentsField.text = choice.arguments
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
        id: programField

        objectName: setting.kind + "Program"
        width: parent.width
        visible: choice.own
        label: "Program"
        note: "Its whole path"
        mono: true
        problem: choice.problem
    }
    TextField {
        id: argumentsField

        objectName: setting.kind + "Arguments"
        width: parent.width
        visible: choice.own
        label: "Arguments"
        note: "%TARGET_PATH% stands for what is opened"
        mono: true
    }
    Connections {
        target: programField.input

        function onEditingFinished() { setting.keep() }
    }
    Connections {
        target: argumentsField.input

        function onEditingFinished() { setting.keep() }
    }
}
