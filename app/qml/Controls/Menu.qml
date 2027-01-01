import QtQuick
import QtQuick.Templates as T
import AsyaForGit

// A menu, and inside another menu a submenu. `title` is its name; in a MenuBar an "&" in it marks the Alt key. Open it with
// `openAt`. Arrows, Home, End and first letters move, Enter chooses, Esc closes.
T.Menu {
    id: control

    readonly property string name: title.replace("&", "")

    // An entry was chosen, in this menu or one inside it. The menus are closed and the keyboard is back by then.
    signal acted()

    // `left` and `top` are in the coordinates of `item`.
    function openAt(item: Item, left: real, top: real, byKeyboard: bool) {
        parent = item
        x = left
        y = top
        keeper.prepare(byKeyboard)
        open()
        if (byKeyboard)
            goTo(-1, 1)
    }

    // The next entry from `from` that can be chosen, round the ends.
    function goTo(from: int, step: int) {
        for (let tried = 0, index = from; tried < count; ++tried) {
            index = (index + step + count) % count
            const entry = itemAt(index) as T.MenuItem
            if (entry && entry.visible && entry.enabled) {
                currentIndex = index
                keeper.give(entry, Qt.TabFocusReason)
                return
            }
        }
    }

    function goToLetter(letter: string): bool {
        const wanted = letter.toLocaleLowerCase()
        for (let step = 1; step <= count; ++step) {
            const index = (Math.max(-1, currentIndex) + step + count) % count
            const entry = itemAt(index) as T.MenuItem
            if (entry && entry.visible && entry.enabled && entry.text.toLocaleLowerCase().startsWith(wanted)) {
                currentIndex = index
                keeper.give(entry, Qt.TabFocusReason)
                return true
            }
        }
        return false
    }

    // MenuItem calls it before it does what it says.
    function finish() {
        let outermost = control
        for (let above = (outermost.parent as T.MenuItem)?.menu; above; above = (above.parent as T.MenuItem)?.menu)
            outermost = above
        dismiss()
        outermost.acted()
    }

    popupType: T.Popup.Item
    cascade: true
    overlap: -Theme.space2
    focus: true
    margins: Theme.space6
    padding: Theme.menuPadding
    closePolicy: T.Popup.CloseOnEscape | T.Popup.CloseOnPressOutside
    implicitWidth: Math.max(Theme.menuWidth, implicitContentWidth + leftPadding + rightPadding)
    implicitHeight: implicitContentHeight + topPadding + bottomPadding

    delegate: MenuItem {}

    // Not bound: the entry that gets the keyboard says so to the menu, in the middle of what gave it.
    onCurrentIndexChanged: (contentItem as ListView).currentIndex = currentIndex

    // Qt chooses what lies under the pointer, even one that only rests there while the keys move. The pointer counts from when it moves.
    property bool pointerMoved: false
    property point restedAt: Qt.point(-1, -1)
    onOpened: {
        pointerMoved = !keeper.byKeyboard
        restedAt = Qt.point(-1, -1)
    }

    contentItem: ListView {
        // A menu that was opened by pointer has no current entry, and its keys count all the same.
        focus: true
        implicitWidth: {
            let widest = 0
            for (let index = 0; index < control.count; ++index)
                widest = Math.max(widest, control.itemAt(index)?.implicitWidth ?? 0)
            return widest
        }
        implicitHeight: contentHeight
        model: control.contentModel
        keyNavigationEnabled: false
        highlightMoveDuration: 0
        boundsBehavior: Flickable.StopAtBounds
        interactive: contentHeight > height
        clip: interactive

        T.ScrollBar.vertical: ScrollBar {}

        HoverHandler {
            onPointChanged: {
                const at = point.scenePosition
                if (control.restedAt.x >= 0 && (control.restedAt.x !== at.x || control.restedAt.y !== at.y))
                    control.pointerMoved = true
                control.restedAt = Qt.point(at.x, at.y)
            }
        }

        Keys.onPressed: (event) => {
            // From here on the keys choose, until the pointer moves again.
            control.pointerMoved = false
            control.restedAt = Qt.point(-1, -1)
            const plain = !(event.modifiers & (Qt.ControlModifier | Qt.AltModifier | Qt.MetaModifier))
            if (event.key === Qt.Key_Home)
                control.goTo(-1, 1)
            else if (event.key === Qt.Key_End)
                control.goTo(control.count, -1)
            // Qt's own way up from the first entry closes the menu.
            else if (event.key === Qt.Key_Tab || (plain && event.key === Qt.Key_Down))
                control.goTo(control.currentIndex, 1)
            else if (event.key === Qt.Key_Backtab || (plain && event.key === Qt.Key_Up))
                control.goTo(control.currentIndex < 0 ? control.count : control.currentIndex, -1)
            else if (!plain || event.text.trim().length !== 1 || !control.goToLetter(event.text))
                return
            event.accepted = true
        }
    }

    background: FloatingSurface {}

    readonly property PopupKeeper keeper: PopupKeeper {
        popup: control
        name: control.name
    }
}
