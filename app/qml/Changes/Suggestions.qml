pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Templates as T
import AsyaForGit

// What is suggested for the word at the cursor: people after "@", issues after "#", emoji after ":". The field keeps the keyboard and gives its
// keys here first (`keysFirst`). Nothing is chosen at first, so Enter and Tab do what they always do; the arrows choose, and then these take it.
Item {
    id: suggestions

    // The TextInput or TextEdit with the keyboard. None closes the list.
    property var input: null
    property bool forCoAuthor: false

    readonly property alias open: popup.visible
    property int current: -1
    // What `current` stands for. The answer of the service can come after it was chosen, with others before it.
    property string chosenWords: ""

    // The field has another text, and did not say so itself.
    signal taken()

    function look() {
        if (input)
            Mentions.look(input.text, input.cursorPosition, forCoAuthor)
        else
            Mentions.leave()
    }
    function move(step: int) {
        const count = Mentions.names.length
        // One place more than there are suggestions: the text itself.
        current = (current + 1 + step + count + 1) % (count + 1) - 1
        chosenWords = Mentions.inserts[current] ?? ""
        if (current >= 0)
            popup.contentItem.Accessible.announce(spoken(current) + ", " + (current + 1) + " of " + count, Accessible.Assertive)
    }
    function spoken(index: int): string {
        const name = Mentions.names[index] ?? "", detail = Mentions.details[index] ?? ""
        return name === detail ? name : name + " " + detail
    }
    function take(index: int) {
        const words = Mentions.inserts[index]
        if (!input || words === undefined)
            return
        const from = Mentions.from
        input.remove(from, input.cursorPosition)
        input.insert(from, forCoAuthor ? words : words + " ")
        Mentions.leave()
        taken()
    }

    onInputChanged: Mentions.leave()
    Keys.onPressed: (event) => {
        const plain = event.modifiers === Qt.NoModifier || event.modifiers === Qt.KeypadModifier
        if (!open || !plain)
            return
        const takes = event.key === Qt.Key_Return || event.key === Qt.Key_Enter || event.key === Qt.Key_Tab
        if (event.key === Qt.Key_Down || event.key === Qt.Key_Up)
            move(event.key === Qt.Key_Down ? 1 : -1)
        else if (event.key === Qt.Key_Escape)
            Mentions.leave()
        else if (takes && current >= 0)
            take(current)
        else
            return
        event.accepted = true
    }

    Connections {
        target: suggestions.input
        ignoreUnknownSignals: true

        // Later: a TextEdit moves its cursor after it told of the text, and both come for one key.
        function onTextChanged() { Qt.callLater(suggestions.look) }
        // Going through a text asks for nothing.
        function onCursorPositionChanged() {
            if (suggestions.open)
                Qt.callLater(suggestions.look)
        }
    }
    Connections {
        target: Mentions

        function onShownChanged() {
            suggestions.current = suggestions.chosenWords.length > 0 ? Mentions.inserts.indexOf(suggestions.chosenWords) : -1
            if (suggestions.current < 0)
                suggestions.chosenWords = ""
        }
    }

    T.Popup {
        id: popup

        objectName: "suggestions"
        parent: suggestions.input
        popupType: T.Popup.Item
        closePolicy: T.Popup.NoAutoClose
        focus: false
        margins: Theme.space8
        padding: Theme.menuPadding
        visible: suggestions.input !== null && Mentions.names.length > 0
        width: Theme.noteWidth
        implicitHeight: contentItem.implicitHeight + topPadding + bottomPadding
        // Over the line: the box stands at the lower end of the window.
        x: suggestions.input?.cursorRectangle.x ?? 0
        y: (suggestions.input?.cursorRectangle.y ?? 0) - height - Theme.space4
        onOpened: {
            const count = Mentions.names.length
            contentItem.Accessible.announce((count === 1 ? "1 suggestion" : count + " suggestions") + ", arrow down chooses")
        }

        background: FloatingSurface {}
        contentItem: Column {
            Accessible.role: Accessible.List
            Accessible.name: "Suggestions"

            Repeater {
                model: Mentions.names

                delegate: Rectangle {
                    id: row

                    required property int index
                    required property string modelData
                    readonly property bool chosen: index === suggestions.current

                    objectName: "suggestion" + index
                    width: parent?.width ?? 0
                    height: Theme.menuRow
                    radius: Theme.radiusControl
                    color: chosen ? Theme.selection : pointer.containsMouse ? Theme.hover : Theme.none

                    Label {
                        id: name

                        objectName: "suggestionName"
                        anchors { left: parent.left; leftMargin: Theme.space10; verticalCenter: parent.verticalCenter }
                        width: Math.min(Math.ceil(implicitWidth), parent.width / 2)
                        weight: Theme.weightMedium
                        color: row.chosen ? Theme.selectionText : Theme.text
                        text: row.modelData
                        elide: Text.ElideRight
                    }
                    Label {
                        objectName: "suggestionDetail"
                        anchors { left: name.right; leftMargin: Theme.space8; right: parent.right; rightMargin: Theme.space10; verticalCenter: parent.verticalCenter }
                        color: row.chosen ? Theme.selectionText : Theme.muted
                        text: Mentions.details[row.index] ?? ""
                        elide: Text.ElideRight
                    }
                    MouseArea {
                        id: pointer

                        anchors.fill: parent
                        hoverEnabled: true
                        onClicked: suggestions.take(row.index)
                    }

                    Accessible.role: Accessible.ListItem
                    Accessible.name: suggestions.spoken(index)
                    Accessible.selected: chosen
                    Accessible.onPressAction: suggestions.take(index)
                }
            }
        }
    }
}
