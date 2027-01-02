pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Templates as T
import AsyaForGit

// A list of any length: it makes only the rows in sight. The `delegate` is a ListRow. One Tab stop; the arrows go from row to row.
//
// It holds where the keyboard is (`currentIndex`) and nothing else. What is chosen, what a row does and which one starts with the
// letters typed is decided by who owns the model, asked through the signals.
FocusScope {
    id: pane

    // What is asked for by `chosen`: this row alone, this one more or less, or all from the last choice to here.
    enum Choice { Only, Toggle, Range }
    enum Place { Before, On, After }

    required property string name
    property alias model: rows.model
    property alias delegate: rows.delegate
    property alias currentIndex: rows.currentIndex
    readonly property alias count: rows.count
    readonly property alias view: rows
    // The role that says which group a row is in; the model is sorted by it.
    property string groupRole
    // Several rows can be chosen, with Shift and Ctrl.
    property bool extended: false
    // Letters typed in the list go there instead of choosing a row.
    property SearchField filter: null
    // A Menu for the row in `menuIndex`.
    property Component menu: null
    property int menuIndex: -1
    // Said in the middle while there are no rows.
    property string emptyText
    // `Drag.keys` it takes; none takes nothing. Every drop needs its entry in a menu as well.
    property list<string> dropKeys: []
    property bool dropsOn: true
    property bool dropsBetween: false
    // The keyboard came or moved here by a key, so the row shows the ring.
    property bool byKeys: false

    property bool pointing: false
    function takeFocusByPointer() {
        pointing = true
        rows.forceActiveFocus(Qt.MouseFocusReason)
        pointing = false
        byKeys = false
    }

    signal chosen(int index, int choice)
    signal allChosen()
    signal opened(int index)
    // Space: the check box of the row, or of all that are chosen. A box in a row is `inRow` and never has the keyboard itself.
    signal toggled(int index)
    // Clicked, after `chosen`: for lists where one click is enough.
    signal tapped(int index)
    // To find and make current the next row that starts with it.
    signal typed(string letters)
    signal dropped(int index, int place, var source)

    function goTo(index: int, choice: int) {
        if (count === 0)
            return
        currentIndex = Math.max(0, Math.min(count - 1, index))
        rows.positionViewAtIndex(currentIndex, ListView.Contain)
        chosen(currentIndex, choice)
    }

    function openMenu(index: int, item: Item, left: real, top: real, byKeyboard: bool) {
        if (!menu || index < 0)
            return
        menuIndex = index
        loader.active = true
        const shown = loader.item as Menu
        shown.openAt(item, left, top, byKeyboard)
    }

    Component {
        id: heading

        GroupHeading {
            required property string section

            width: ListView.view.width
            text: section
        }
    }

    readonly property int rowsInSight: Math.max(1, Math.floor(rows.height / Math.max(1, rows.currentItem?.height ?? Theme.rowList)) - 1)

    // Arrows and the like; what is left is not for a list.
    function takeMove(event: var): bool {
        let to = -1
        switch (event.key) {
        case Qt.Key_Up: to = Math.max(0, currentIndex - 1); break
        case Qt.Key_Down: to = currentIndex + 1; break
        case Qt.Key_PageUp: to = Math.max(0, currentIndex - rowsInSight); break
        case Qt.Key_PageDown: to = currentIndex + rowsInSight; break
        case Qt.Key_Home: to = 0; break
        case Qt.Key_End: to = count - 1; break
        default: return false
        }
        if (event.modifiers & (Qt.AltModifier | Qt.MetaModifier))
            return false
        if (count === 0)
            return true
        byKeys = true
        if (extended && event.modifiers & Qt.ControlModifier) {
            // Only the keyboard moves; Ctrl+Space chooses there.
            currentIndex = Math.max(0, Math.min(count - 1, to))
            rows.positionViewAtIndex(currentIndex, ListView.Contain)
        } else {
            goTo(to, extended && event.modifiers & Qt.ShiftModifier ? ListPane.Range : ListPane.Only)
        }
        return true
    }

    // Something to write, and not Esc, Backspace or Delete, which have a text as well.
    function isLetter(event: var): bool {
        const held = event.modifiers & (Qt.ControlModifier | Qt.AltModifier | Qt.MetaModifier)
        return !held && event.text.length > 0 && event.text >= " " && event.text !== "\u007f"
    }

    function takeKey(event: var): bool {
        if (takeMove(event))
            return true
        const held = event.modifiers & (Qt.ControlModifier | Qt.AltModifier | Qt.MetaModifier)
        if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter) {
            if (held || currentIndex < 0)
                return false
            opened(currentIndex)
        } else if (event.key === Qt.Key_Menu || event.key === Qt.Key_F10 && event.modifiers === Qt.ShiftModifier) {
            if (!menu || !rows.currentItem)
                return false
            openMenu(currentIndex, rows.currentItem, Theme.space14, rows.currentItem.height, true)
        } else if (extended && event.key === Qt.Key_A && event.modifiers === Qt.ControlModifier) {
            allChosen()
        } else if (event.key === Qt.Key_Space && letters.length === 0) {
            if (currentIndex < 0)
                return false
            byKeys = true
            if (extended && event.modifiers & Qt.ControlModifier)
                chosen(currentIndex, ListPane.Toggle)
            else
                toggled(currentIndex)
        } else if (isLetter(event)) {
            byKeys = true
            type(event.text)
        } else {
            return false
        }
        return true
    }

    // The keyboard is in the filter: the row it moves to is read out, since it doesn't get the focus.
    function takeKeyOfFilter(event: var): bool {
        const inText = event.key === Qt.Key_Home || event.key === Qt.Key_End
        const opens = event.key === Qt.Key_Return || event.key === Qt.Key_Enter
        if (opens)
            return takeKey(event)
        if (inText || !takeMove(event))
            return false
        Qt.callLater(pane.sayRow)
        return true
    }
    signal said(string text)
    function sayRow() {
        const words = String(rows.currentItem?.Accessible.name ?? "")
        if (words.length === 0)
            return
        Accessible.announce(words)
        said(words)
    }

    property string letters
    function type(letter: string) {
        if (filter) {
            filter.text += letter
            filter.input.forceActiveFocus(Qt.ShortcutFocusReason)
            filter.input.cursorPosition = filter.text.length
            filter.edited()
            return
        }
        letters += letter
        pause.restart()
        typed(letters)
    }
    Timer {
        id: pause

        interval: Theme.typingPause
        onTriggered: pane.letters = ""
    }

    implicitWidth: Theme.sidebarWidth
    implicitHeight: Math.min(Theme.listLongest, rows.contentHeight)

    ListView {
        id: rows

        objectName: "listView"
        anchors.fill: parent
        focus: true
        activeFocusOnTab: true
        clip: true
        reuseItems: true
        boundsBehavior: Flickable.StopAtBounds
        // The mouse drags rows, not the view.
        acceptedButtons: Qt.NoButton
        keyNavigationEnabled: false
        highlightMoveDuration: 0
        highlightFollowsCurrentItem: false
        currentIndex: -1

        section.property: pane.groupRole
        // Over a plain list of words Qt makes a group of every word, also without a role.
        section.delegate: pane.groupRole.length > 0 ? heading : null

        T.ScrollBar.vertical: ScrollBar {}

        // By Tab with no row current yet: the first one, or the keyboard would be nowhere to be seen.
        onActiveFocusChanged: {
            pane.byKeys = activeFocus && !pane.pointing
            if (activeFocus && currentIndex < 0 && count > 0)
                currentIndex = 0
        }
        Keys.onPressed: (event) => event.accepted = pane.takeKey(event)

        Accessible.role: Accessible.List
        Accessible.name: pane.name
        Accessible.description: count === 0 ? pane.emptyText : ""
    }

    // An empty list still takes the focus and shows it.
    FocusRing {
        shown: rows.activeFocus && rows.count === 0
        inside: true
    }

    Label {
        objectName: "emptyText"
        anchors { left: parent.left; right: parent.right; margins: Theme.space14; verticalCenter: parent.verticalCenter }
        visible: rows.count === 0 && text.length > 0
        horizontalAlignment: Text.AlignHCenter
        wrapMode: Text.Wrap
        tone: Label.Muted
        text: pane.emptyText
    }

    DropArea {
        id: drop

        property int index: -1
        property int place: ListPane.On
        property real rowTop: 0
        property real rowHeight: 0
        // Of the row that was under the pointer when it moved last: that one was meant.
        property string seen

        function look(x: real, y: real) {
            const item = rows.itemAt(x + rows.contentX, y + rows.contentY)
            seen = (item as ListRow)?.identity ?? ""
            index = item ? rows.indexAt(x + rows.contentX, y + rows.contentY) : -1
            if (!item)
                return
            rowTop = item.y - rows.contentY
            rowHeight = item.height
            const part = (y - rowTop) / Math.max(1, rowHeight)
            // Between two rows and on one: the middle half is the row.
            const edge = pane.dropsOn ? 0.25 : 0.5
            place = !pane.dropsBetween ? ListPane.On : part < edge ? ListPane.Before : part >= 1 - edge ? ListPane.After : ListPane.On
        }

        // Rows came or went under a resting pointer. What is there now was not meant, so nothing is marked until it moves.
        function lookAgain() {
            if (!containsDrag || index < 0)
                return
            const meant = seen
            look(drag.x, drag.y)
            if (seen !== meant)
                index = -1
        }

        anchors.fill: parent
        enabled: pane.dropKeys.length > 0
        keys: pane.dropKeys
        onEntered: (drag) => look(drag.x, drag.y)
        onPositionChanged: (drag) => look(drag.x, drag.y)
        onExited: index = -1
        onDropped: (event) => {
            const marked = index
            const meant = seen
            const part = place
            look(event.x, event.y)
            const at = index
            index = -1
            if (marked < 0 || at < 0 || seen !== meant || place !== part)
                return
            event.accept()
            pane.dropped(at, place, event.source)
        }

        Connections {
            target: rows

            function onCountChanged() { Qt.callLater(drop.lookAgain) }
        }

        // Near an end the list goes on under what is dragged.
        Timer {
            readonly property int step: drop.drag.y < Theme.rowList ? -1 : drop.drag.y > drop.height - Theme.rowList ? 1 : 0

            running: drop.containsDrag && step !== 0
            interval: Theme.dropScrollPause
            repeat: true
            onTriggered: {
                const last = Math.max(rows.originY, rows.originY + rows.contentHeight - rows.height)
                rows.contentY = Math.max(rows.originY, Math.min(last, rows.contentY + step * Theme.rowList))
                drop.look(drop.drag.x, drop.drag.y)
            }
        }

        Rectangle {
            objectName: "dropMark"
            visible: drop.containsDrag && drop.index >= 0
            width: parent.width
            y: drop.place === ListPane.After ? drop.rowTop + drop.rowHeight - height : drop.rowTop
            height: drop.place === ListPane.On ? drop.rowHeight : Theme.dropLine
            color: drop.place === ListPane.On ? Theme.none : Theme.accent
            border.width: drop.place === ListPane.On ? Theme.dropLine : 0
            border.color: Theme.accent
            radius: drop.place === ListPane.On ? Theme.radiusControl : 0
        }
    }

    Loader {
        id: loader

        active: false
        sourceComponent: pane.menu
    }
}
