import QtQuick

// F6 goes from part to part of the window, Shift+F6 back. A part gets the keyboard where it had it the last time, or on its first control.
Item {
    id: round

    // In the order in which they are gone through. Those that are not shown are left out.
    property list<Item> parts
    // Where each part had the keyboard.
    property var last: new Map()
    readonly property Item focused: Window.activeFocusItem

    function isIn(one: Item, around: Item): bool {
        for (let at = one; at; at = at.parent) {
            if (at === around)
                return true
        }
        return false
    }

    function partOf(item: Item): int {
        for (let index = 0; index < parts.length; ++index) {
            if (isIn(item, parts[index]))
                return index
        }
        return -1
    }

    // The control that gets the keyboard in a part, or null if it has none.
    function targetIn(part: Item): Item {
        const before = last.get(part)
        // It may be gone meanwhile, and is null for the function then.
        if (isIn(before, part) && before.visible && before.enabled)
            return before
        const first = part.nextItemInFocusChain(true)
        return first && first !== part && isIn(first, part) ? first : null
    }

    function go(step: int) {
        const count = parts.length
        const from = partOf(focused)
        for (let tried = 1; tried <= count; ++tried) {
            const part = parts[(((from < 0 && step < 0 ? count : from) + tried * step) % count + count) % count]
            const target = part.visible ? targetIn(part) : null
            if (target) {
                target.forceActiveFocus(Qt.TabFocusReason)
                return
            }
        }
    }

    onFocusedChanged: {
        const index = partOf(focused)
        if (index >= 0)
            last.set(parts[index], focused)
    }

    Shortcut {
        sequence: "F6"
        onActivated: round.go(1)
    }
    Shortcut {
        sequence: "Shift+F6"
        onActivated: round.go(-1)
    }
}
