import QtQuick
import QtTest
import AsyaForGit

TestCase {
    id: testCase

    name: "Menus"
    // Wide enough for the longest entry with the largest text.
    width: 1000
    height: 500
    visible: true
    when: windowShown

    property var done: []

    function init() {
        done = []
        mouseMove(testCase, width - 1, height - 1)
    }
    function cleanup() { Session.reset() }

    Component {
        id: menuMaker

        Item {
            property alias menu: menu
            property alias opener: opener

            width: testCase.width
            height: testCase.height

            Button { id: opener; text: "Open"; onClicked: menu.openAt(opener, 0, height, visualFocus) }
            Menu {
                id: menu

                title: "Worktree"

                MenuItem { objectName: "off"; text: "Merge"; enabled: false; reason: "There is only one branch" }
                MenuItem { objectName: "rename"; text: "Rename…"; keys: "Ctrl+Shift+R"; onTriggered: testCase.done.push(opener.activeFocus ? "rename, keyboard back" : "rename") }
                MenuSeparator {}
                MenuItem { objectName: "delete"; text: "Delete…"; danger: true; onTriggered: testCase.done.push("delete") }
                MenuItem { objectName: "marked"; text: "Side by side"; markable: true; marked: true }
                Menu {
                    title: "Copy"

                    MenuItem { objectName: "copyName"; text: "Name"; onTriggered: testCase.done.push("name") }
                    MenuItem { text: "Path" }
                }
            }
        }
    }
    Component {
        id: barMaker

        FocusScope {
            property alias bar: menus
            property alias field: field
            property alias other: other

            width: testCase.width
            height: testCase.height
            Keys.onPressed: (event) => menus.keyPressed(event)
            Keys.onReleased: (event) => menus.keyReleased(event)

            MenuBar {
                id: menus

                Menu {
                    title: "&File"

                    MenuItem { text: "New repository"; onTriggered: testCase.done.push(field.input.activeFocus ? "new, keyboard back" : "new") }
                }
                Menu {
                    title: "&Edit"

                    MenuItem { text: "Undo" }
                }
            }
            TextField { id: field; y: 100; focus: true; label: "Summary" }
            Button { id: other; y: 200; text: "Commit" }
        }
    }
    Component {
        id: contextMaker

        Rectangle {
            property alias context: context

            width: 200
            height: 100
            focus: true

            ContextMenu {
                id: context

                menu: Menu {
                    title: "File"

                    MenuItem { text: "Discard…"; onTriggered: testCase.done.push("discard") }
                }
            }
        }
    }

    function make(maker) {
        const item = createTemporaryObject(maker, testCase)
        verify(item)
        return item
    }
    function entry(holder, name) { return findChild(holder.menu.contentItem, name) }

    function test_by_keyboard() {
        const holder = make(menuMaker)
        holder.opener.forceActiveFocus(Qt.TabFocusReason)
        keyClick(Qt.Key_Return)
        tryVerify(() => holder.menu.opened)
        verify(entry(holder, "rename").visualFocus, "the first that can be chosen")
        keyClick(Qt.Key_End)
        keyClick(Qt.Key_Home)
        keyClick(Qt.Key_Down)
        verify(entry(holder, "delete").visualFocus, "the ring goes along")
        verify(Qt.colorEqual(entry(holder, "delete").ink, Theme.text), "readable under the overlay")
        keyClick(Qt.Key_Up)
        keyClick(Qt.Key_Return)
        compare(done, ["rename, keyboard back"])
        verify(!holder.menu.visible)
        verify(holder.opener.visualFocus)
    }
    function test_letters_and_esc() {
        const holder = make(menuMaker)
        holder.opener.forceActiveFocus(Qt.TabFocusReason)
        keyClick(Qt.Key_Return)
        tryVerify(() => holder.menu.opened)
        keyClick("d")
        verify(entry(holder, "delete").visualFocus)
        keyClick("m")
        verify(entry(holder, "delete").activeFocus, "what is off is passed over")
        keyClick(Qt.Key_Escape)
        verify(!holder.menu.visible)
        verify(holder.opener.activeFocus)
        compare(done, [])
    }
    function test_by_pointer() {
        const holder = make(menuMaker)
        mouseClick(holder.opener)
        tryVerify(() => holder.menu.opened)
        waitForPolish(testCase.Window.window)
        mouseClick(entry(holder, "off"))
        verify(holder.menu.visible, "what is off does nothing")
        mouseClick(entry(holder, "delete"))
        compare(done, ["delete"])
        mouseClick(holder.opener)
        tryVerify(() => holder.menu.opened)
        mouseClick(testCase, 600, 450)
        tryVerify(() => !holder.menu.visible)
    }
    // Up from the first entry goes to the last, as Down goes back from there.
    function test_arrows_go_round_the_ends_data() { return [{ tag: "by keyboard", byKeyboard: true }, { tag: "by pointer", byKeyboard: false }] }
    function test_arrows_go_round_the_ends(data) {
        const holder = make(menuMaker)
        if (data.byKeyboard) {
            holder.opener.forceActiveFocus(Qt.TabFocusReason)
            keyClick(Qt.Key_Return)
        } else {
            mouseClick(holder.opener)
        }
        tryVerify(() => holder.menu.opened)
        keyClick(Qt.Key_Home)
        const first = holder.menu.currentIndex
        keyClick(Qt.Key_Up)
        verify(holder.menu.opened)
        const last = holder.menu.currentIndex
        verify(last > first)
        keyClick(Qt.Key_Down)
        compare(holder.menu.currentIndex, first)
        keyClick(Qt.Key_Escape)
    }
    function test_a_submenu() {
        const holder = make(menuMaker)
        holder.opener.forceActiveFocus(Qt.TabFocusReason)
        keyClick(Qt.Key_Return)
        tryVerify(() => holder.menu.opened)
        keyClick("c")
        keyClick(Qt.Key_Right)
        const sub = holder.menu.menuAt(5)
        tryVerify(() => sub.opened)
        keyClick(Qt.Key_Left)
        tryVerify(() => !sub.visible)
        verify(holder.menu.visible)
        keyClick(Qt.Key_Right)
        tryVerify(() => sub.opened)
        keyClick(Qt.Key_Home)
        keyClick(Qt.Key_Return)
        compare(done, ["name"])
        verify(!holder.menu.visible)
        verify(holder.opener.activeFocus)
    }
    function test_what_is_drawn_and_spoken() {
        const holder = make(menuMaker)
        mouseClick(holder.opener)
        tryVerify(() => holder.menu.opened)
        waitForPolish(testCase.Window.window)
        const off = entry(holder, "off")
        verify(Qt.colorEqual(off.ink, Theme.faint))
        compare(off.Accessible.description, "There is only one branch")
        verify(off.height > Theme.menuRow)
        const rename = entry(holder, "rename")
        compare([rename.height, rename.Accessible.role, rename.Accessible.description], [32, Accessible.MenuItem, "Ctrl+Shift+R"])
        verify(Qt.colorEqual(entry(holder, "delete").ink, Theme.negative))
        verify(entry(holder, "marked").Accessible.checked)
        compare(findChild(entry(holder, "marked"), "menuMark").glyph, "check")
        verify(holder.menu.width >= Theme.menuWidth)
        Session.contrastTheme = true
        mouseMove(rename, 10, 10)
        tryCompare(findChild(rename, "pressFill").border, "width", 2)
        Session.textScale = 2.0
        compare(rename.height, 64)
    }

    function test_the_bar_by_alt_and_letter() {
        // A Mac has its own menu bar, and Qt knows no letters with Alt there: Option writes signs.
        if (Qt.platform.os === "osx")
            skip("no Alt and letter on macOS")
        const window = make(barMaker)
        window.field.forceActiveFocus()
        keyClick(Qt.Key_F, Qt.AltModifier)
        const file = window.bar.menuAt(0)
        tryVerify(() => file.visible)
        tryVerify(() => file.itemAt(0).activeFocus)
        keyClick(Qt.Key_Return)
        compare(done, ["new, keyboard back"])
    }
    function test_the_bar_by_alt_alone_and_f10() {
        const window = make(barMaker)
        window.field.forceActiveFocus()
        keyPress(Qt.Key_Alt, Qt.AltModifier)
        verify(window.bar.showsLetters)
        keyRelease(Qt.Key_Alt)
        compare(window.bar.focusedIndex, 0)
        keyClick(Qt.Key_Right)
        compare(window.bar.focusedIndex, 1)
        keyClick(Qt.Key_Right)
        compare(window.bar.focusedIndex, 0)
        keyClick(Qt.Key_Escape)
        verify(window.field.input.activeFocus)
        keyClick(Qt.Key_F10)
        compare(window.bar.focusedIndex, 0)
        keyClick(Qt.Key_Down)
        tryVerify(() => window.bar.menuAt(0).visible)
        keyClick(Qt.Key_Escape)
        tryVerify(() => !window.bar.menuAt(0).visible)
        compare(window.bar.focusedIndex, 0, "Esc closes the menu, then leaves the bar")
        keyClick(Qt.Key_F10)
        verify(window.field.input.activeFocus)
    }
    function test_what_had_the_keyboard_long_ago_does_not_get_it() {
        const window = make(barMaker)
        window.field.forceActiveFocus()
        window.bar.enter()
        verify(window.bar.cameFrom)
        window.other.forceActiveFocus(Qt.MouseFocusReason)
        compare(window.bar.cameFrom, null)
        mouseClick(window.bar.itemAt(1))
        const edit = window.bar.menuAt(1)
        tryVerify(() => edit.visible)
        mouseClick(edit.itemAt(0))
        tryVerify(() => !edit.visible)
        verify(window.other.activeFocus)
    }
    function test_nothing_is_cut_data() {
        return [{ tag: "100 %", scale: 1.0 }, { tag: "200 %", scale: 2.0 }]
    }
    function test_nothing_is_cut(data) {
        Session.textScale = data.scale
        const holder = make(menuMaker)
        const rename = holder.menu.itemAt(1)
        rename.text = "Update from the default branch"
        rename.subject = "longer-bow"
        holder.menu.openAt(holder.opener, 0, 40, false)
        tryVerify(() => holder.menu.opened)
        waitForRendering(rename)
        for (const name of ["menuText", "menuSubject"]) {
            const part = findChild(rename, name)
            verify(!part.truncated && part.width >= part.implicitWidth, name)
        }
        const off = entry(holder, "off")
        off.reason = "A long reason that goes on. ".repeat(20)
        verify(off.implicitWidth < Theme.noteWidth + 100)
        off.enabled = true
        verify(off.implicitWidth < 150 * data.scale, "a reason counts only while it is shown")
    }
    function test_a_hidden_separator_takes_no_room() {
        const holder = make(menuMaker)
        mouseClick(holder.opener)
        tryVerify(() => holder.menu.opened)
        waitForPolish(testCase.Window.window)
        const line = holder.menu.itemAt(2)
        const before = holder.menu.implicitHeight
        compare(line.implicitHeight, 9)
        line.visible = false
        compare(line.implicitHeight, 0)
        tryCompare(holder.menu, "implicitHeight", before - 9)
    }

    function test_the_words_of_the_bar() {
        const window = make(barMaker)
        const item = window.bar.itemAt(0)
        compare([item.words, item.Accessible.name, item.contentItem.text], ["File", "File", "File"])
        verify(!findChild(item, "letterLine").visible)
        window.bar.enter()
        verify(findChild(item, "letterLine").visible)
        mouseClick(item)
        tryVerify(() => window.bar.menuAt(0).visible)
        compare(window.bar.menuAt(0).name, "File")
    }

    function test_a_context_menu_data() {
        return [{ tag: "right click", key: 0, modifiers: 0 }, { tag: "menu key", key: Qt.Key_Menu, modifiers: Qt.NoModifier }, { tag: "Shift+F10", key: Qt.Key_F10, modifiers: Qt.ShiftModifier }]
    }
    function test_a_context_menu(data) {
        const place = make(contextMaker)
        place.forceActiveFocus()
        verify(!place.context.open)
        if (data.key === 0)
            mouseClick(place, 50, 40, Qt.RightButton)
        else
            keyClick(data.key, data.modifiers)
        tryVerify(() => place.context.open)
        keyClick(Qt.Key_Down)
        if (data.key !== 0)
            keyClick(Qt.Key_Home)
        keyClick(Qt.Key_Return)
        compare(done, ["discard"])
        verify(place.activeFocus)
    }
}
