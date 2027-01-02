pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Templates as T
import AsyaForGit

// One line to write in, with its label above and help or what is wrong below.
FocusScope {
    id: field

    property string label
    // For screen readers, where no label is shown.
    property string name: label.length > 0 ? label : placeholder
    property string placeholder
    property string note
    property string problem
    property string glyph
    property string keys
    property bool mono: false
    // What SSH asks for, or the application secret of an own Bitbucket Data Center; nothing else (DESIGN §5, app/tests/typed_fields.rs).
    property bool secret: false
    property bool readOnly: false
    property bool searches: false
    // Room at the end for a button of whoever builds on this.
    property real endSpace: 0
    // Who gets the keys before the field does, such as a list of suggestions.
    property list<Item> keysFirst

    property alias text: line.text
    property alias input: line
    property alias maximumLength: line.maximumLength
    property alias validator: line.validator

    // Typed, pasted or cut by the user, not set by the program.
    signal edited()
    signal accepted()

    function selectAll() {
        line.forceActiveFocus(Qt.ShortcutFocusReason)
        line.selectAll()
    }

    implicitWidth: Theme.fieldWidth
    implicitHeight: line.y + line.height + (below.visible ? Theme.space6 + below.implicitHeight : 0)

    Label {
        id: heading

        width: parent.width
        visible: text.length > 0
        textStyle: Label.Md
        tone: Label.Soft
        weight: Theme.weightMedium
        text: field.label
        elide: Text.ElideRight
        // The field says it.
        Accessible.ignored: true
    }

    T.TextField {
        id: line

        objectName: "fieldInput"
        y: heading.visible ? heading.height + Theme.space6 : 0
        width: parent.width
        height: Theme.control
        focus: true
        leftPadding: Theme.space10 + (picture.visible ? picture.width + Theme.space8 : 0)
        rightPadding: Theme.space10 + Math.max(field.endSpace, hint.visible ? hint.width + Theme.space4 : 0)
        topPadding: 0
        bottomPadding: 0
        verticalAlignment: TextInput.AlignVCenter
        readOnly: field.readOnly
        selectByMouse: true
        // The words stay marked while the menu about them is open.
        persistentSelection: edit.open
        // These keys take words away here. Elsewhere they remove the repository from the list, or discard all changes.
        Keys.forwardTo: field.keysFirst
        Keys.onShortcutOverride: (event) => event.accepted = event.key === Qt.Key_Backspace && (event.modifiers & Qt.ControlModifier) !== 0
        font.family: field.mono || field.secret ? Theme.monoFontFamily : Theme.fontFamily
        font.pixelSize: field.mono ? Theme.mono : Theme.textBase
        color: enabled ? Theme.text : Theme.faint
        selectionColor: Theme.selection
        selectedTextColor: Theme.selectionText
        placeholderText: field.placeholder
        placeholderTextColor: enabled ? Theme.muted : Theme.faint
        echoMode: field.secret ? TextInput.Password : TextInput.Normal
        inputMethodHints: field.secret ? Qt.ImhSensitiveData | Qt.ImhNoPredictiveText | Qt.ImhNoAutoUppercase : Qt.ImhNone
        onTextEdited: field.edited()
        onAccepted: field.accepted()

        background: FieldFrame {
            focused: line.activeFocus
            wrong: field.problem.length > 0
        }

        Icon {
            id: picture

            x: Theme.space10
            anchors.verticalCenter: parent.verticalCenter
            size: Theme.iconSmall
            glyph: field.glyph
        }
        // The template draws none.
        Text {
            objectName: "fieldPlaceholder"
            anchors { left: parent.left; leftMargin: line.leftPadding; right: parent.right; rightMargin: line.rightPadding; verticalCenter: parent.verticalCenter }
            visible: line.length === 0 && line.preeditText.length === 0
            text: line.placeholderText
            textFormat: Text.PlainText
            font: line.font
            color: line.placeholderTextColor
            elide: Text.ElideRight
            Accessible.ignored: true
        }
        KeyHint {
            id: hint

            anchors { right: parent.right; rightMargin: Theme.space8; verticalCenter: parent.verticalCenter }
            keys: field.keys
            visible: keys.length > 0 && line.length === 0
        }
        ContextMenu {
            id: edit

            keyPlace: Qt.point(line.cursorRectangle.x, line.height)
            menu: EditMenu { editor: line }
        }

        Accessible.role: Accessible.EditableText
        Accessible.name: field.name
        // Qt gives no name of a hidden field away, and without one nobody would know what to type.
        Accessible.description: [field.secret ? field.name : "", field.problem, field.note, Theme.shownKeys(field.keys)].filter(part => part.length > 0).join(". ")
        Accessible.passwordEdit: field.secret
        Accessible.readOnly: field.readOnly
        Accessible.searchEdit: field.searches
    }

    FieldWords {
        id: below

        anchors { left: parent.left; right: parent.right; top: line.bottom; topMargin: Theme.space6 }
        note: field.note
        problem: field.problem
    }
}
