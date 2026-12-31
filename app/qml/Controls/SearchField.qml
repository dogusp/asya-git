import QtQuick
import AsyaForGit

// Filters what stands under it. While it has the keyboard the arrows move through `list` and Enter opens what is chosen there; Esc
// empties it first.
TextField {
    id: field

    property ListPane list: null
    // How much was found, "3 branches": read out a moment after typing.
    property string found

    signal said(string text)

    placeholder: "Filter"
    searches: true
    glyph: "search"
    endSpace: clear.visible ? clear.width - Theme.space6 : 0

    function clearText() {
        text = ""
        edited()
        input.forceActiveFocus(Qt.OtherFocusReason)
    }

    onFoundChanged: if (input.activeFocus && found.length > 0) pause.restart()
    Timer {
        id: pause

        interval: Theme.typingPause
        onTriggered: {
            field.Accessible.announce(field.found)
            field.said(field.found)
        }
    }

    IconButton {
        id: clear

        objectName: "clearSearch"
        anchors.right: parent.right
        y: field.input.y + Math.round((field.input.height - height) / 2)
        visible: field.text.length > 0
        glyph: "close"
        glyphSize: Theme.iconSmall
        text: "Clear"
        // Esc does it from the keyboard.
        focusPolicy: Qt.NoFocus
        onClicked: field.clearText()
    }

    Keys.onPressed: (event) => {
        if (event.key === Qt.Key_Escape && text.length > 0) {
            clearText()
            event.accepted = true
        } else if (list) {
            event.accepted = list.takeKeyOfFilter(event)
        }
    }
}
