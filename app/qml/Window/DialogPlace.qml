import QtQuick
import AsyaForGit

// Where dialogs are opened: each is made when it is asked for and gone when it is closed, so none is kept that nobody sees. Those about the open
// repository close when another one or another of its worktrees opens: what they show is not about that one.
Item {
    id: place

    property Dialog current: null
    readonly property string here: Repository.key + "\n" + Repository.folder
    // All that are open, the last one over the others.
    property var all: []

    // `dialog` is a Component of a Dialog, `properties` what it starts with. The one that is open stays under it.
    function open(dialog: Component, properties: var, byKeyboard: bool): Dialog {
        const made = dialog.createObject(place, properties ?? {}) as Dialog
        if (!made)
            return null
        made.closed.connect(() => {
            place.all = place.all.filter(other => other !== made)
            place.current = place.all[place.all.length - 1] ?? null
            // After whoever else hears of it.
            Qt.callLater(() => made.destroy())
        })
        all = [...all, made]
        current = made
        made.show(byKeyboard)
        return made
    }

    onHereChanged: {
        for (const dialog of [...all].reverse()) {
            if (dialog.ofRepository)
                dialog.close()
        }
    }
}
