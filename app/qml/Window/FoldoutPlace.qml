import QtQuick
import AsyaForGit

// Where the foldouts of the toolbar are opened: one at a time, made when it is asked for and gone when it is closed.
Item {
    id: place

    property Foldout current: null
    // The button it hangs from, which shows that it is open.
    readonly property Item button: current?.button ?? null
    // For F6, which goes to and from it.
    readonly property Item part: current?.contentItem ?? null

    // `foldout` is a Component of a Foldout. The button of the one that is open closes it.
    function toggle(foldout: Component, button: Item, byKeyboard: bool) {
        const isOpen = current?.button === button
        current?.close()
        if (isOpen)
            return
        const made = foldout.createObject(place, { button: button }) as Foldout
        if (!made)
            return
        made.closed.connect(() => {
            if (place.current === made)
                place.current = null
            Qt.callLater(() => made.destroy())
        })
        current = made
        made.show(byKeyboard)
    }
}
