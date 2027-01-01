import QtQuick
import QtTest
import AsyaForGit

TestCase {
    id: testCase

    name: "Popups"
    width: 900
    height: 700
    visible: true
    when: windowShown

    property var done: []

    function init() {
        done = []
        mouseMove(testCase, width - 1, height - 1)
    }
    function cleanup() { Session.reset() }

    Component {
        id: dialogMaker

        Item {
            property alias dialog: dialog
            property alias opener: opener
            property alias field: field
            property alias wanted: wanted
            property alias cancel: cancel

            width: testCase.width
            height: testCase.height

            Button { id: opener; text: "Open"; onClicked: dialog.show(visualFocus) }
            Dialog {
                id: dialog

                title: "Rename branch"
                defaultButton: wanted
                cancelButton: cancel
                initialFocusItem: field
                onRejected: testCase.done.push("rejected")
                buttons: [
                    Button { id: cancel; text: "Cancel"; onClicked: dialog.reject() },
                    Button { id: wanted; text: "Rename branch"; kind: Button.Primary; onClicked: testCase.done.push("renamed") }
                ]

                TextField { id: field; width: parent.width; label: "Name" }
            }
        }
    }
    Component { id: bareMaker; Dialog { title: "About"; Label { text: "Asya for Git" } } }
    Component {
        id: foldoutMaker

        Item {
            property alias foldout: foldout
            property alias button: part
            property alias other: other
            property alias filter: filter

            width: testCase.width
            height: testCase.height

            Row {
                ToolbarButton { id: part; caption: "Current branch"; value: "main"; opens: true; open: foldout.visible; onClicked: foldout.visible ? foldout.close() : foldout.show(visualFocus) }
                ToolbarButton { id: other; caption: "Fetched"; value: "Fetch origin"; onClicked: testCase.done.push("fetch") }
            }
            Button { y: 300; x: 600; text: "Below"; onClicked: testCase.done.push("below") }
            Foldout {
                id: foldout

                button: part
                name: "Branches"
                initialFocusItem: filter

                contentItem: FocusScope { SearchField { id: filter; width: parent.width } }
            }
        }
    }
    Component {
        id: tipMaker

        Item {
            property alias tip: tip

            x: 300
            y: 200
            width: 40
            height: 20

            ToolTip { id: tip; text: "Diff options"; keys: "Ctrl+D" }
        }
    }

    function make(maker) {
        const item = createTemporaryObject(maker, testCase)
        verify(item)
        return item
    }
    // The ring is on the opener in any case: what `show` is told counts for more.
    function openDialog(holder, byKeyboard) {
        holder.opener.forceActiveFocus(Qt.TabFocusReason)
        holder.dialog.show(byKeyboard)
        tryVerify(() => holder.dialog.opened)
    }

    function test_enter_presses_the_wanted_button() {
        const holder = make(dialogMaker)
        openDialog(holder, true)
        verify(holder.field.input.activeFocus)
        keyClick(Qt.Key_Return)
        compare(done, ["renamed"])
        holder.wanted.enabled = false
        keyClick(Qt.Key_Return)
        compare(done, ["renamed"])
    }
    function test_a_dialog_that_deletes_starts_on_cancel() {
        const holder = make(dialogMaker)
        holder.wanted.kind = Button.Danger
        openDialog(holder, true)
        verify(holder.cancel.visualFocus)
        holder.field.forceActiveFocus()
        keyClick(Qt.Key_Return)
        compare(done, [], "Enter alone deletes nothing")
    }
    function test_esc_closes_and_the_keyboard_goes_back() {
        const holder = make(dialogMaker)
        openDialog(holder, true)
        keyClick(Qt.Key_Escape)
        verify(!holder.dialog.visible)
        compare(done, ["rejected"])
        verify(holder.opener.visualFocus)
    }
    function test_the_cross_closes() {
        const holder = make(dialogMaker)
        openDialog(holder, false)
        mouseClick(findChild(holder.dialog.header, "dialogClose"))
        verify(!holder.dialog.visible)
        compare(done, ["rejected"])
        verify(holder.opener.activeFocus && !holder.opener.visualFocus)
    }
    function test_without_a_word_the_ring_decides() {
        const holder = make(dialogMaker)
        for (const reason of [Qt.TabFocusReason, Qt.MouseFocusReason]) {
            holder.opener.focus = false
            holder.opener.forceActiveFocus(reason)
            holder.dialog.open()
            tryVerify(() => holder.dialog.opened)
            compare(holder.dialog.keeper.byKeyboard, reason === Qt.TabFocusReason)
            keyClick(Qt.Key_Escape)
            verify(!holder.dialog.visible)
            compare(holder.opener.visualFocus, reason === Qt.TabFocusReason)
        }
    }
    function test_what_is_off_does_not_get_the_keyboard() {
        const holder = make(dialogMaker)
        holder.field.enabled = false
        holder.wanted.enabled = false
        openDialog(holder, true)
        verify(holder.cancel.visualFocus)
    }
    function test_the_foot_comes_with_a_problem_alone() {
        const dialog = make(bareMaker)
        dialog.show(false)
        tryVerify(() => dialog.opened)
        compare(dialog.footer.implicitHeight, 0)
        dialog.problem = "No connection"
        tryVerify(() => dialog.footer.visible && findChild(dialog.footer, "dialogProblem").visible)
        dialog.problem = ""
        tryVerify(() => !dialog.footer.visible)
    }
    function test_what_the_user_clicked_keeps_the_keyboard() {
        const holder = make(foldoutMaker)
        holder.button.forceActiveFocus(Qt.TabFocusReason)
        holder.foldout.show(true)
        tryVerify(() => holder.foldout.opened)
        mousePress(holder.other)
        verify(holder.other.activeFocus)
        holder.foldout.close()
        verify(holder.other.activeFocus)
        mouseRelease(holder.other)
    }
    function test_tab_stays_inside() {
        const holder = make(dialogMaker)
        openDialog(holder, true)
        const popup = holder.dialog.contentItem.parent
        for (let step = 0; step < 6; ++step) {
            keyClick(Qt.Key_Tab)
            let inside = testCase.Window.window.activeFocusItem
            while (inside && inside !== popup)
                inside = inside.parent
            compare(inside, popup, "after " + (step + 1))
        }
    }
    function test_a_problem_is_shown_and_said_and_the_words_stay() {
        const holder = make(dialogMaker)
        openDialog(holder, true)
        keyClick("x")
        const height = holder.dialog.height
        holder.dialog.problem = "A branch with this name exists"
        const note = findChild(holder.dialog.footer, "dialogProblem")
        verify(note.visible)
        compare(note.Accessible.name, "Error: A branch with this name exists")
        tryVerify(() => holder.dialog.height > height)
        compare(holder.field.text, "x")
    }
    function test_a_locked_dialog_stays() {
        const holder = make(dialogMaker)
        openDialog(holder, true)
        holder.dialog.locked = true
        keyClick(Qt.Key_Escape)
        mouseClick(findChild(holder.dialog.header, "dialogClose"))
        verify(holder.dialog.visible)
        holder.dialog.locked = false
        keyClick(Qt.Key_Escape)
        verify(!holder.dialog.visible)
    }
    function test_a_dialog_fits_its_window_with_large_text() {
        Session.textScale = 2.0
        const holder = make(dialogMaker)
        holder.dialog.preferredWidth = 2000
        openDialog(holder, true)
        compare(holder.dialog.width, testCase.width - 2 * Theme.dialogMargin)
        verify(holder.dialog.y >= Theme.dialogMargin)
        compare(findChild(holder.dialog.header, "dialogTitle").Accessible.role, Accessible.Heading)
        compare(holder.dialog.contentItem.parent.Accessible.name, "Rename branch")
    }
    function test_the_buttons_stand_at_the_right_in_order() {
        const holder = make(dialogMaker)
        openDialog(holder, false)
        waitForPolish(testCase.Window.window)
        const right = holder.wanted.mapToItem(holder.dialog.footer, holder.wanted.width, 0).x
        fuzzyCompare(right, holder.dialog.width - Theme.space20, 1)
        verify(holder.cancel.x < holder.wanted.x)
    }

    function test_a_foldout_opens_under_its_button() {
        const holder = make(foldoutMaker)
        holder.button.forceActiveFocus(Qt.TabFocusReason)
        keyClick(Qt.Key_Return)
        tryVerify(() => holder.foldout.opened)
        verify(holder.filter.input.activeFocus)
        compare(holder.foldout.y, holder.button.height)
        compare(holder.foldout.scrimTop, 52)
        compare(holder.foldout.width, 400)
        verify(holder.button.Accessible.expanded)
        keyClick(Qt.Key_Escape)
        verify(!holder.foldout.visible)
        verify(holder.button.visualFocus)
    }
    function test_the_scrim_closes_a_foldout_and_nothing_under_it_is_pressed() {
        const holder = make(foldoutMaker)
        mouseClick(holder.button)
        tryVerify(() => holder.foldout.opened)
        mouseClick(testCase, 620, 315)
        tryVerify(() => !holder.foldout.visible)
        compare(done, [])
    }
    function test_the_toolbar_works_over_an_open_foldout() {
        const holder = make(foldoutMaker)
        mouseClick(holder.button)
        tryVerify(() => holder.foldout.opened)
        mouseClick(holder.other)
        compare(done, ["fetch"])
        mouseClick(holder.button)
        tryVerify(() => !holder.foldout.visible)
    }

    function test_a_tooltip_waits_and_can_be_put_away() {
        const tip = make(tipMaker).tip
        tip.wanted = true
        verify(!tip.visible, "not at once")
        tryVerify(() => tip.visible, 3000)
        compare(findChild(tip.contentItem, "toolTipText").text, "Diff options")
        compare(tip.y, 20 + Theme.space6)
        keyClick(Qt.Key_Escape)
        tryVerify(() => !tip.visible)
        tip.wanted = false
        tip.wanted = true
        tryVerify(() => tip.visible, 3000)
        tip.wanted = false
        tryVerify(() => !tip.visible)
    }
    function test_an_empty_tooltip_never_shows() {
        const tip = make(tipMaker).tip
        tip.text = ""
        tip.wanted = true
        wait(Theme.tooltipDelay + 100)
        verify(!tip.visible)
    }

    function test_surfaces_in_a_contrast_theme() {
        Session.contrastTheme = true
        const holder = make(dialogMaker)
        openDialog(holder, false)
        const surface = findChild(holder.dialog.background, "surface")
        compare(surface.border.width, 2)
        verify(Qt.colorEqual(surface.color, Session.contrastWindow))
        compare(findChild(holder.dialog.background, "shadow").color.a, 0)
    }
}
