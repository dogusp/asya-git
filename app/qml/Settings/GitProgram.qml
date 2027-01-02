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

    FolderPicker {
        id: picker

        onPicked: (path) => {
            line.text = path
            line.touched = true
            line.input.forceActiveFocus(Qt.OtherFocusReason)
            setting.git.choose(path)
        }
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
                objectName: "gitChoose"
                text: "Choose…"
                // In a Flatpak the system would hand over another path than the one at which Git runs.
                visible: picker.available && picker.hasPrograms && !picker.failed
                enabled: !picker.picking && !setting.git.busy
                reason: picker.picking ? "The dialog is open already" : "It is being tried…"
                onClicked: picker.pickProgram("Choose the Git program", line.text.trim().length > 0 ? line.text : setting.git.program)
                Accessible.name: "Choose the Git program"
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
