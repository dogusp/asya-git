import QtQuick
import AsyaForGit

// The ground of one row in a ListPane. What stands on it takes its colours from `ink` and `inkSoft`, since a chosen row is filled
// with the accent. In an `extended` pane the model says what is `chosen`.
Item {
    id: row

    required property int index
    // What a screen reader hears of the row.
    required property string spoken
    // What the row is about, where something can be dropped on it: after a change of the model another row can lie under the pointer.
    property string identity
    readonly property ListPane pane: ListView.view?.parent as ListPane
    readonly property bool current: ListView.isCurrentItem
    property bool chosen: current && !(pane?.extended ?? false)
    readonly property bool onAccent: chosen && enabled
    readonly property color ink: !enabled ? Theme.faint : onAccent ? Theme.accentOn : Theme.text
    readonly property color inkSoft: !enabled ? Theme.faint : onAccent ? Theme.accentOn : Theme.muted
    readonly property alias hovered: hover.hovered

    default property alias content: holder.data

    implicitHeight: Theme.rowList
    width: ListView.view?.width ?? 0

    function choose(modifiers: int) {
        if (!pane)
            return
        pane.takeFocusByPointer()
        pane.goTo(index, !pane.extended ? ListPane.Only
                       : modifiers & Qt.ShiftModifier ? ListPane.Range
                       : modifiers & (Session.system === "macos" ? Qt.ControlModifier | Qt.MetaModifier : Qt.ControlModifier) ? ListPane.Toggle
                       : ListPane.Only)
    }

    Rectangle {
        anchors.fill: parent
        color: row.onAccent ? Theme.accentFill : Theme.none

        PressFill { hovered: row.enabled && hover.hovered && !row.onAccent }
    }

    Item {
        id: holder

        anchors.fill: parent
        anchors.leftMargin: Theme.space14
        anchors.rightMargin: Theme.space14
    }

    FocusRing {
        shown: row.activeFocus && (row.pane?.byKeys ?? false)
        inside: true
        targetRadius: 0
        onAccent: row.onAccent
    }

    HoverHandler { id: hover }
    TapHandler {
        // What was held as the button went down.
        property int held: Qt.NoModifier

        objectName: "rowTaps"
        acceptedButtons: Qt.LeftButton
        onPressedChanged: if (pressed) held = point.modifiers
        onSingleTapped: {
            row.choose(held)
            row.pane?.tapped(row.index)
        }
        onDoubleTapped: row.pane?.opened(row.index)
    }
    TapHandler {
        acceptedButtons: Qt.RightButton
        onTapped: (eventPoint) => {
            // Several chosen rows stay chosen: the menu is about all of them.
            if (!row.chosen)
                row.choose(Qt.NoModifier)
            row.pane?.openMenu(row.index, row, eventPoint.position.x, eventPoint.position.y, false)
        }
    }

    Accessible.role: Accessible.ListItem
    Accessible.name: spoken
    Accessible.selectable: true
    Accessible.selected: chosen
    Accessible.focusable: true
    Accessible.focused: activeFocus
    Accessible.onPressAction: {
        choose(Qt.NoModifier)
        pane?.opened(index)
    }
}
