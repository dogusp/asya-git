pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Templates as T
import AsyaForGit

// A field whose value is a branch: its list opens under it, with a filter, as there can be thousands. It asks with `asked(reference)`, the full name; who
// keeps the value sets `branch`.
T.AbstractButton {
    id: field

    required property string name
    property string branch
    readonly property bool open: panel.visible

    signal asked(string reference)

    function openList(byKeyboard: bool) {
        items.load("branches", "")
        search.text = ""
        items.filter("")
        pane.currentIndex = items.first
        panel.keeper.prepare(byKeyboard)
        panel.open()
    }
    // The second tap of a double one comes after the first has closed it.
    function pick() {
        if (!panel.opened)
            return
        const key = (pane.view.currentItem as ItemRow)?.key ?? ""
        panel.close()
        if (key !== "")
            asked(key)
    }

    implicitWidth: Theme.fieldWidth
    implicitHeight: Theme.control
    horizontalPadding: Theme.space10
    verticalPadding: 0
    focusPolicy: Qt.StrongFocus
    hoverEnabled: enabled
    onClicked: openList(visualFocus)
    Keys.onPressed: (event) => {
        const opens = [Qt.Key_Return, Qt.Key_Enter, Qt.Key_F4, Qt.Key_Down].includes(event.key)
        if (opens)
            openList(true)
        event.accepted = opens
    }

    contentItem: Item {
        Icon {
            id: picture

            anchors.verticalCenter: parent.verticalCenter
            size: Theme.iconSmall
            glyph: "branch"
        }
        Label {
            objectName: "pickedBranch"
            anchors { left: picture.right; leftMargin: Theme.space8; right: arrow.left; rightMargin: Theme.space8; verticalCenter: parent.verticalCenter }
            tone: field.branch.length > 0 ? Label.Normal : Label.Muted
            text: field.branch.length > 0 ? field.branch : "Choose…"
            elide: Text.ElideMiddle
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
        focused: field.visualFocus || panel.visible

        PressFill {
            hovered: field.enabled && field.hovered
            pressed: field.down
            radius: parent.radius
        }
    }

    Accessible.role: Accessible.ComboBox
    Accessible.name: [name, branch].filter(part => part.length > 0).join(", ")
    Accessible.expandable: true
    Accessible.expanded: panel.visible
    Accessible.onPressAction: openList(true)

    ItemList {
        id: items

        onShownChanged: if (pane.currentIndex < 0) pane.currentIndex = first
    }
    T.Popup {
        id: panel

        readonly property PopupKeeper keeper: PopupKeeper {
            popup: panel
            name: field.name
        }

        objectName: "branchPanel"
        popupType: T.Popup.Item
        parent: field
        y: field.height + Theme.space4
        width: Theme.foldoutWidth
        height: Theme.listLongest
        margins: Theme.space6
        padding: Theme.borderWidth
        focus: true
        closePolicy: T.Popup.CloseOnEscape | T.Popup.CloseOnPressOutside
        onOpened: keeper.give(search.input, keeper.reason)

        background: FloatingSurface {}
        contentItem: Item {
            SearchField {
                id: search

                objectName: "pickerFilter"
                anchors { left: parent.left; right: parent.right; top: parent.top; margins: Theme.space8 }
                name: "Filter branches"
                list: pane
                found: items.found
                onEdited: {
                    items.filter(text)
                    pane.currentIndex = items.first
                }
            }
            ListPane {
                id: pane

                objectName: "pickerList"
                anchors { left: parent.left; right: parent.right; top: search.bottom; topMargin: Theme.space8; bottom: parent.bottom }
                name: "Branches"
                model: items
                groupRole: "group"
                filter: search
                emptyText: items.loading ? "Looking for branches…" : "No branch has this in its name"
                delegate: ItemRow {}
                onOpened: field.pick()
                onTapped: field.pick()
            }
        }
    }
}
