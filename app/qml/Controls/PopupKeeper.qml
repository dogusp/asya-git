import QtQuick
import QtQuick.Templates as T
import AsyaForGit

// What every popup of ours has in common: it fades in, says its name, and gives the keyboard back to what had it. It closes at
// once, without a fade, so that a key pressed right after `Esc` never lands in something that is on its way out.
QtObject {
    id: keeper

    required property T.Popup popup
    property string name
    // One of Accessible's roles, where Qt has none for this kind of popup.
    property int role: Accessible.NoRole

    // Opened by a key: the focus it sets and gives back is shown.
    property bool byKeyboard: false
    // Who opens it has said so with `prepare`. Without a word, it was a key if what had the focus showed it.
    property bool told: false
    property Item returnTo: null

    readonly property Item item: popup.contentItem ? popup.contentItem.parent : null
    readonly property int reason: byKeyboard ? Qt.TabFocusReason : Qt.PopupFocusReason

    function prepare(byKey: bool) {
        byKeyboard = byKey
        told = true
    }

    // Qt leaves the reason as it was where the item has the focus already, and the reason decides whether the ring shows.
    function give(target: Item, why: int) {
        target.forceActiveFocus(why)
        const now = target.Window.window?.activeFocusItem ?? null
        const control = now as T.Control
        if (control && isIn(now, target))
            control.focusReason = why
    }

    function isIn(one: Item, around: Item): bool {
        for (let at = one; at; at = at.parent) {
            if (at === around)
                return true
        }
        return false
    }

    // The popup that holds an item, or null for one in the window itself.
    function popupOf(target: Item): Item {
        const overlay = target?.T.Overlay.overlay ?? null
        for (let one = target; one && overlay; one = one.parent) {
            if (one.parent === overlay)
                return one
        }
        return null
    }

    // Controls and fields both say why they have the focus, without a type in common.
    function clicked(target: var): bool {
        return target.focusReason === Qt.MouseFocusReason
    }

    function giveBack() {
        const target = returnTo
        const shown = target?.visible && target.enabled
        returnTo = null
        const now = target?.Window.window?.activeFocusItem ?? null
        const around = popupOf(now)
        // Something that opened meanwhile, a dialog out of a menu, keeps the keyboard, and so does what the user clicked. Qt has put
        // the focus back into the window by now, with a reason of its own, so one from the pointer is the user's.
        const elsewhere = now && !isIn(now, item) && !isIn(target, now) && !isIn(now, target)
        const taken = elsewhere && (around && around !== popupOf(target) || clicked(now))
        if (shown && !taken)
            give(target, reason)
        byKeyboard = false
    }

    function speak() {
        if (!item)
            return
        item.Accessible.name = name
        if (role !== Accessible.NoRole)
            item.Accessible.role = role
    }
    onNameChanged: speak()
    onItemChanged: speak()
    Component.onCompleted: speak()

    readonly property NumberAnimation fade: NumberAnimation {
        target: keeper.popup
        property: "opacity"
        from: 0
        to: 1
        duration: Theme.durationNormal
        easing.type: Theme.easingIn
    }

    readonly property Connections moves: Connections {
        target: keeper.popup

        function onAboutToShow() {
            const before = keeper.popup.parent?.Window.window?.activeFocusItem ?? null
            keeper.returnTo = before
            if (!keeper.told)
                keeper.byKeyboard = (before as T.Control)?.visualFocus ?? false
            keeper.told = false
            keeper.fade.restart()
        }
        function onClosed() {
            keeper.giveBack()
        }
    }
}
