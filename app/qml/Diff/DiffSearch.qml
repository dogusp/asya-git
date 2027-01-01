import QtQuick
import AsyaForGit

// Finds text in the diff. Enter goes on, Shift+Enter back, Esc empties the field and then closes it.
Rectangle {
    id: bar

    property int found: 0
    property int foundAt: 0
    property bool foundMore: false
    // Whether what was found is known already.
    property bool answered: false
    property alias text: field.text
    readonly property string words: text.length === 0 || !answered ? "" : found === 0 ? "Not found" : foundAt + " of " + found + (foundMore ? "+" : "")

    signal searched(string text)
    signal wentOn(bool forward)
    signal closed()

    function start() {
        field.input.forceActiveFocus(Qt.ShortcutFocusReason)
        field.input.selectAll()
    }

    implicitHeight: field.implicitHeight + 2 * Theme.space6
    color: Theme.raised

    SearchField {
        id: field

        objectName: "diffSearch"
        anchors { left: parent.left; leftMargin: Theme.space12; verticalCenter: parent.verticalCenter }
        width: Theme.fieldWidth
        placeholder: "Find in this diff"
        found: bar.words
        // The diff can be large, so not at every letter.
        onEdited: wait.restart()
        Keys.onReturnPressed: (event) => bar.go(event)
        Keys.onEnterPressed: (event) => bar.go(event)
        Keys.onEscapePressed: (event) => {
            // With something in it the field empties itself.
            event.accepted = text.length === 0
            if (event.accepted)
                bar.closed()
        }
    }
    function go(event: var) {
        if (wait.running) {
            wait.stop()
            searched(text)
        } else {
            wentOn(!(event.modifiers & Qt.ShiftModifier))
        }
    }
    Timer {
        id: wait

        interval: Theme.durationSlow
        onTriggered: bar.searched(bar.text)
    }
    Row {
        anchors { left: field.right; leftMargin: Theme.space12; verticalCenter: parent.verticalCenter }
        spacing: Theme.space4

        Label {
            objectName: "foundWords"
            anchors.verticalCenter: parent.verticalCenter
            rightPadding: Theme.space8
            textStyle: Label.Md
            tone: Label.Soft
            text: bar.words
        }
        IconButton {
            objectName: "findBefore"
            glyph: "chevron-up"
            text: "Previous"
            keys: "Shift+Enter"
            enabled: bar.found > 0
            onClicked: bar.wentOn(false)
        }
        IconButton {
            objectName: "findNext"
            glyph: "chevron-down"
            text: "Next"
            keys: "Enter"
            enabled: bar.found > 0
            onClicked: bar.wentOn(true)
        }
    }
    IconButton {
        objectName: "closeSearch"
        anchors { right: parent.right; rightMargin: Theme.space8; verticalCenter: parent.verticalCenter }
        glyph: "close"
        text: "Close the search"
        keys: "Esc"
        onClicked: bar.closed()
    }
    Rectangle {
        anchors { left: parent.left; right: parent.right; bottom: parent.bottom }
        height: Theme.borderWidth
        color: Theme.border
    }
}
