import QtQuick
import AsyaForGit

// "Choose Git…": which one the app runs. It is tried before it is used.
FocusScope {
    id: setting

    // The bridge's object for it.
    readonly property alias git: choice
    property alias text: line.text
    property alias input: line.input

    // Git was found, or another one is used now.
    signal taken()

    GitChoice {
        id: choice

        onTaken: setting.taken()
    }

    implicitWidth: Theme.fieldWidth
    implicitHeight: parts.implicitHeight

    Column {
        id: parts

        width: parent.width
        spacing: Theme.space10

        StoredField {
            id: line

            objectName: "gitProgram"
            width: parent.width
            focus: true
            label: "Git program"
            placeholder: "The usual one"
            mono: true
            note: setting.git.version.length > 0 ? "Git " + setting.git.version + " runs, from " + setting.git.program : "Its whole path. Git 2.39 or newer is needed."
            stored: setting.git.chosen ? setting.git.program : ""
            problem: setting.git.problem
            onAccepted: use.click()
        }
        Row {
            spacing: Theme.space8

            Button {
                id: use

                objectName: "gitUse"
                text: "Use this Git"
                enabled: !setting.git.busy && line.text.trim().length > 0
                reason: setting.git.busy ? "It is being tried…" : "Type where it is"
                onClicked: setting.git.choose(line.text)
            }
            Button {
                objectName: "gitUsual"
                text: "Use the usual one"
                visible: setting.git.chosen
                enabled: !setting.git.busy
                reason: "It is being tried…"
                onClicked: {
                    line.touched = false
                    setting.git.choose("")
                }
            }
        }
    }
}
