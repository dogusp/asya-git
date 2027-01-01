pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Templates as T
import AsyaForGit

// Several lines to write in, or with `readOnly` to read and copy. Tab goes on to the next control. Whoever wants Ctrl+Enter takes
// it as `submitted`.
FocusScope {
    id: field

    property string label
    property string name: label.length > 0 ? label : placeholder
    property string placeholder
    property string note
    property string problem
    property bool mono: false
    property bool readOnly: false
    // How many lines it is high. It fills a height that is set.
    property int lines: Theme.fieldLines
    // Who gets the keys before the field does, such as a list of suggestions.
    property list<Item> keysFirst

    property alias text: area.text
    property alias input: area

    // The text is another one, whoever changed it.
    signal edited()
    signal submitted()

    readonly property real lineSize: mono ? Theme.monoLine : Theme.textBaseLine

    implicitWidth: Theme.fieldWidth
    implicitHeight: frame.y + Math.ceil(lines * lineSize) + 2 * Theme.space6 + (below.visible ? Theme.space6 + below.implicitHeight : 0)

    Label {
        id: heading

        width: parent.width
        visible: text.length > 0
        textStyle: Label.Md
        tone: Label.Soft
        weight: Theme.weightMedium
        text: field.label
        elide: Text.ElideRight
        Accessible.ignored: true
    }

    FieldFrame {
        id: frame

        y: heading.visible ? heading.height + Theme.space6 : 0
        width: parent.width
        height: parent.height - y - (below.visible ? Theme.space6 + below.height : 0)
        focused: area.activeFocus
        wrong: field.problem.length > 0
    }

    Flickable {
        id: flick

        anchors.fill: frame
        anchors.margins: Theme.borderWidth
        clip: true
        boundsBehavior: Flickable.StopAtBounds
        // The pointer marks text here.
        acceptedButtons: Qt.NoButton

        T.ScrollBar.vertical: ScrollBar {}

        // Keeps the cursor in sight and the content as high as the text.
        T.TextArea.flickable: T.TextArea {
            id: area

            objectName: "areaInput"
            focus: true
            leftPadding: Theme.space10
            rightPadding: Theme.space10
            topPadding: Theme.space6
            bottomPadding: Theme.space6
            readOnly: field.readOnly
            selectByMouse: true
            // Off by itself for a text that can only be read.
            selectByKeyboard: true
            persistentSelection: edit.open
            // These keys take words away here. Elsewhere they remove the repository from the list, or discard all changes.
            Keys.forwardTo: field.keysFirst
            Keys.onShortcutOverride: (event) => event.accepted = event.key === Qt.Key_Backspace && (event.modifiers & Qt.ControlModifier) !== 0
            textFormat: TextEdit.PlainText
            wrapMode: TextEdit.Wrap
            font.family: field.mono ? Theme.monoFontFamily : Theme.fontFamily
            font.pixelSize: field.mono ? Theme.mono : Theme.textBase
            color: enabled ? Theme.text : Theme.faint
            selectionColor: Theme.selection
            selectedTextColor: Theme.selectionText
            placeholderText: field.placeholder
            placeholderTextColor: enabled ? Theme.muted : Theme.faint
            // Unlike TextInput it doesn't tell what the user wrote from what the program set, so this comes for both.
            onTextChanged: field.edited()

            Text {
                objectName: "areaPlaceholder"
                x: area.leftPadding
                y: area.topPadding
                width: area.width - area.leftPadding - area.rightPadding
                visible: area.length === 0 && area.preeditText.length === 0
                text: area.placeholderText
                textFormat: Text.PlainText
                font: area.font
                color: area.placeholderTextColor
                wrapMode: Text.Wrap
                Accessible.ignored: true
            }
            ContextMenu {
                id: edit

                keyPlace: Qt.point(area.cursorRectangle.x, area.cursorRectangle.y + area.cursorRectangle.height)
                menu: EditMenu { editor: area }
            }

            Keys.onPressed: (event) => {
                if (event.key === Qt.Key_Tab && event.modifiers === Qt.NoModifier || event.key === Qt.Key_Backtab) {
                    const forward = event.key === Qt.Key_Tab
                    area.nextItemInFocusChain(forward).forceActiveFocus(forward ? Qt.TabFocusReason : Qt.BacktabFocusReason)
                    event.accepted = true
                } else if ((event.key === Qt.Key_Return || event.key === Qt.Key_Enter) && event.modifiers & Qt.ControlModifier) {
                    field.submitted()
                    event.accepted = true
                }
            }

            Accessible.role: Accessible.EditableText
            Accessible.name: field.name
            Accessible.description: [field.problem, field.note].filter(part => part.length > 0).join(". ")
            Accessible.multiLine: true
            Accessible.readOnly: field.readOnly
        }
    }

    FieldWords {
        id: below

        anchors { left: parent.left; right: parent.right; bottom: parent.bottom }
        height: implicitHeight
        note: field.note
        problem: field.problem
    }
}
