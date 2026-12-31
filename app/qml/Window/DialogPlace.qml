import QtQuick
import AsyaForGit

// Where dialogs are opened: each is made when it is asked for and gone when it is closed, so none is kept that nobody sees.
Item {
    id: place

    property Dialog current: null

    // `dialog` is a Component of a Dialog, `properties` what it starts with. The one that is open stays under it.
    function open(dialog: Component, properties: var, byKeyboard: bool): Dialog {
        const made = dialog.createObject(place, properties ?? {}) as Dialog
        if (!made)
            return null
        const before = current
        made.closed.connect(() => {
            if (place.current === made)
                place.current = before
            // After whoever else hears of it.
            Qt.callLater(() => made.destroy())
        })
        current = made
        made.show(byKeyboard)
        return made
    }
}
