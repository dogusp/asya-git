pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Templates as T
import AsyaForGit

// A field whose value comes from a list that opens under it. `choices` is a list of { text, note, glyph }. It asks with
// `asked(index)`; who keeps the value sets `currentIndex`. For names that go into the thousands a Foldout with a ListPane is better.
FocusScope {
    id: field

    property string label
    property string name: label
    property string note
    property string problem
    property var choices: []
    property int currentIndex: -1
    // Shown while nothing is chosen.
    property string placeholder: "Choose…"
    readonly property var current: choices[currentIndex] ?? null
    readonly property bool open: list.visible

    signal asked(int index)

    function openList(byKeyboard: bool) {
        list.keeper.prepare(byKeyboard)
        list.open()
    }
    // Without opening it: arrows and letters, as in every list of this kind.
    function goTo(index: int) {
        if (index >= 0 && index < choices.length && index !== currentIndex)
            asked(index)
    }
    // The next choice from `from` that starts with it, or -1. The same letter again and again goes from one to the next; with more
    // letters it may stay where it is.
    function find(letters: string, from: int): int {
        const count = choices.length
        if (count === 0 || letters.length === 0)
            return -1
        const typed = Array.from(letters.toLocaleLowerCase())
        const same = typed.every(letter => letter === typed[0])
        const wanted = same ? typed[0] : typed.join("")
        for (let step = same ? 1 : 0; step <= count; ++step) {
            const index = (Math.max(from, same ? -1 : 0) + step) % count
            if (choices[index].text.toLocaleLowerCase().startsWith(wanted))
                return index
        }
        return -1
    }

    implicitWidth: Theme.fieldWidth
    implicitHeight: button.y + button.height + (below.visible ? Theme.space6 + below.implicitHeight : 0)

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

    T.AbstractButton {
        id: button

        property string letters

        objectName: "selectButton"
        y: heading.visible ? heading.height + Theme.space6 : 0
        width: parent.width
        height: Theme.control
        horizontalPadding: Theme.space10
        verticalPadding: 0
        focus: true
        focusPolicy: Qt.StrongFocus
        hoverEnabled: enabled
        onClicked: field.openList(visualFocus)

        contentItem: Item {
            Icon {
                id: picture

                anchors.verticalCenter: parent.verticalCenter
                size: Theme.iconSmall
                glyph: field.current?.glyph ?? ""
            }
            Label {
                objectName: "selectValue"
                anchors { left: parent.left; leftMargin: picture.visible ? picture.width + Theme.space8 : 0; right: arrow.left; rightMargin: Theme.space8; verticalCenter: parent.verticalCenter }
                tone: field.current ? Label.Normal : Label.Muted
                text: field.current?.text ?? field.placeholder
                elide: Text.ElideRight
                Accessible.ignored: true
            }
            Icon {
                id: arrow

                anchors { right: parent.right; verticalCenter: parent.verticalCenter }
                size: Theme.iconSmall
                glyph: "chevron-down"
            }
        }

        background: FieldFrame {
            focused: button.visualFocus || list.visible
            wrong: field.problem.length > 0

            PressFill {
                hovered: button.enabled && button.hovered
                pressed: button.down
                radius: parent.radius
            }
        }

        Timer {
            id: pause

            interval: Theme.typingPause
            onTriggered: button.letters = ""
        }

        Keys.onPressed: (event) => {
            const alt = event.modifiers & Qt.AltModifier
            if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter || event.key === Qt.Key_F4 || alt && event.key === Qt.Key_Down)
                field.openList(true)
            else if (event.key === Qt.Key_Down)
                field.goTo(field.currentIndex + 1)
            else if (event.key === Qt.Key_Up)
                field.goTo(field.currentIndex - 1)
            else if (event.key === Qt.Key_Home)
                field.goTo(0)
            else if (event.key === Qt.Key_End)
                field.goTo(field.choices.length - 1)
            else if (rows.isLetter(event) && (event.key !== Qt.Key_Space || letters.length > 0)) {
                letters += event.text
                pause.restart()
                field.goTo(field.find(letters, field.currentIndex))
            } else
                return
            event.accepted = true
        }

        Accessible.role: Accessible.ComboBox
        Accessible.name: [field.name, field.current?.text ?? field.placeholder].filter(part => part.length > 0).join(", ")
        Accessible.description: [field.problem, field.note].filter(part => part.length > 0).join(". ")
        Accessible.expandable: true
        Accessible.expanded: list.visible
        Accessible.onPressAction: field.openList(true)
    }

    FieldWords {
        id: below

        anchors { left: parent.left; right: parent.right; top: button.bottom; topMargin: Theme.space6 }
        note: field.note
        problem: field.problem
    }

    T.Popup {
        id: list

        readonly property PopupKeeper keeper: PopupKeeper {
            popup: list
            name: field.name
        }

        function pick(index: int) {
            close()
            field.goTo(index)
        }

        objectName: "selectList"
        popupType: T.Popup.Item
        parent: button
        y: button.height + Theme.space4
        width: button.width
        height: Math.min(Theme.listLongest, Math.max(Theme.menuRow, rows.view.contentHeight) + 2 * padding)
        margins: Theme.space6
        padding: Theme.menuPadding
        focus: true
        closePolicy: T.Popup.CloseOnEscape | T.Popup.CloseOnPressOutside
        onAboutToShow: {
            rows.currentIndex = field.choices.length > 0 ? Math.max(0, field.currentIndex) : -1
            if (rows.currentIndex >= 0)
                rows.view.positionViewAtIndex(rows.currentIndex, ListView.Contain)
        }
        onOpened: keeper.give(rows.view, keeper.reason)

        background: FloatingSurface {}
        contentItem: ListPane {
            id: rows

            name: field.name
            model: field.choices
            emptyText: "Nothing to choose from"
            onOpened: (index) => list.pick(index)
            onToggled: (index) => list.pick(index)
            onTapped: (index) => list.pick(index)
            onTyped: (letters) => {
                const index = field.find(letters, currentIndex)
                if (index >= 0)
                    goTo(index, ListPane.Only)
            }

            delegate: ListRow {
                id: line

                required property var modelData

                spoken: [modelData.text, modelData.note ?? ""].filter(part => part.length > 0).join(", ")
                implicitHeight: (modelData.note ?? "").length > 0 ? Theme.rowWorktree : Theme.menuRow

                Icon {
                    id: mark

                    anchors.verticalCenter: parent.verticalCenter
                    size: Theme.iconSmall
                    glyph: line.index === field.currentIndex ? "check" : ""
                    color: line.ink
                }
                Column {
                    anchors { left: parent.left; leftMargin: Theme.iconSmall + Theme.space8; right: parent.right; verticalCenter: parent.verticalCenter }

                    Label {
                        width: parent.width
                        text: line.modelData.text
                        color: line.ink
                        elide: Text.ElideRight
                        Accessible.ignored: true
                    }
                    Label {
                        width: parent.width
                        visible: text.length > 0
                        textStyle: Label.Sm
                        text: line.modelData.note ?? ""
                        color: line.inkSoft
                        elide: Text.ElideRight
                        Accessible.ignored: true
                    }
                }
            }
        }
    }
}
