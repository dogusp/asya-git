pragma ComponentBehavior: Bound

import QtQuick
import AsyaForGit

// A few choices as cards, below or beside each other. One Tab stop: the arrows go from card to card and choose, as radio buttons do.
// `choices` is a list of { text, note }. It asks with `asked(index)`; who keeps the choice sets `currentIndex`.
FocusScope {
    id: group

    required property string name
    required property var choices
    property int currentIndex: 0
    property bool sideBySide: false

    signal asked(int index)

    function step(by: int) {
        const count = cards.count
        if (count === 0)
            return
        const next = (Math.max(0, currentIndex) + by + count) % count
        cards.itemAt(next).forceActiveFocus(Qt.TabFocusReason)
        if (next !== currentIndex)
            asked(next)
    }

    implicitWidth: grid.implicitWidth
    implicitHeight: grid.implicitHeight

    Grid {
        id: grid

        readonly property real share: group.sideBySide && cards.count > 0 ? (width - (cards.count - 1) * spacing) / cards.count : width

        anchors { left: parent.left; right: parent.right }
        columns: group.sideBySide ? Math.max(1, cards.count) : 1
        spacing: Theme.space8

        Repeater {
            id: cards

            model: group.choices

            ChoiceCard {
                required property int index
                required property var modelData

                width: grid.share
                title: modelData.text
                note: modelData.note ?? ""
                chosen: index === group.currentIndex
                focus: chosen
                activeFocusOnTab: chosen || group.currentIndex < 0 && index === 0
                onClicked: group.asked(index)
            }
        }
    }

    Keys.onPressed: (event) => {
        if (event.key === Qt.Key_Down || event.key === Qt.Key_Right)
            step(1)
        else if (event.key === Qt.Key_Up || event.key === Qt.Key_Left)
            step(-1)
        else
            return
        event.accepted = true
    }

    Accessible.role: Accessible.Grouping
    Accessible.name: name
}
