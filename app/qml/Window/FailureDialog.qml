pragma ComponentBehavior: Bound

import QtQuick
import AsyaForGit

// What the user asked for did not work: what happened and what became of the work, the ways out, and the text of Git or the service under
// "Details". The next one is shown when this is closed.
Dialog {
    id: dialog

    // The way out that was chosen, or -1.
    property int way: -1
    property bool detailed: false

    function look() {
        if (!Notices.hasProblem || visible)
            return
        way = -1
        detailed = false
        show(false)
    }

    title: Notices.problemTitle
    defaultButton: (ways.count > 0 ? ways.itemAt(ways.count - 1) as Button : null) ?? leave
    cancelButton: leave
    onClosed: Notices.closeProblem(way)
    Component.onCompleted: look()

    readonly property Connections news: Connections {
        target: Notices

        function onShownChanged() {
            dialog.look()
        }
    }

    Label {
        objectName: "failureText"
        width: parent.width
        text: Notices.problemText
        wrapMode: Text.Wrap
    }
    LinkButton {
        objectName: "failureMore"
        visible: Notices.problemDetails.length > 0
        text: dialog.detailed ? "Hide details" : "Details"
        onClicked: dialog.detailed = !dialog.detailed
        Accessible.expandable: true
        Accessible.expanded: dialog.detailed
    }
    TextArea {
        objectName: "failureDetails"
        width: parent.width
        visible: dialog.detailed
        name: "Details"
        mono: true
        readOnly: true
        text: Notices.problemDetails
    }
    Button {
        objectName: "failureCopy"
        visible: dialog.detailed
        small: true
        text: "Copy details"
        onClicked: Shell.copy(Notices.problemDetails)
    }

    buttons: [
        Button {
            id: leave

            objectName: "failureClose"
            text: "Close"
            kind: ways.count > 0 ? Button.Ordinary : Button.Primary
            onClicked: dialog.close()
        },
        Repeater {
            id: ways

            // It takes no room among the buttons itself.
            visible: false
            // The best is the last.
            model: Notices.problemWays.length

            delegate: Button {
                required property int index
                readonly property int number: Notices.problemWays.length - 1 - index

                objectName: "failureWay" + number
                text: Notices.problemWays[number] ?? ""
                kind: number === 0 ? Button.Primary : Button.Ordinary
                onClicked: {
                    dialog.way = number
                    dialog.close()
                }
            }
        }
    ]
}
