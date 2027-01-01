import QtQuick
import AsyaForGit

// A field for a folder, which can be typed or chosen with the system's own dialog. Enter in it is for the dialog around it.
FocusScope {
    id: field

    property alias label: line.label
    property alias text: line.text
    property alias note: line.note
    property alias problem: line.problem
    property alias input: line.input
    // The title of the system's dialog.
    property string title: "Choose a folder"

    signal edited()

    implicitWidth: Theme.fieldWidth
    implicitHeight: line.implicitHeight

    FolderPicker {
        id: picker

        onPicked: (folder) => {
            line.text = folder
            field.edited()
            line.input.forceActiveFocus(Qt.OtherFocusReason)
        }
    }
    TextField {
        id: line

        objectName: "folderInput"
        width: parent.width - (choose.visible ? choose.width + Theme.space8 : 0)
        focus: true
        onEdited: field.edited()
    }
    Button {
        id: choose

        objectName: "folderChoose"
        x: parent.width - width
        y: line.input.y
        visible: picker.available && !picker.failed
        enabled: !picker.picking
        reason: "The dialog is open already"
        text: "Choose…"
        onClicked: picker.pick(field.title, line.text)
        Accessible.name: "Choose the folder"
    }
}
