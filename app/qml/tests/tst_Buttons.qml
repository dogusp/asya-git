import QtQuick
import QtQuick.Templates as T
import QtTest
import AsyaForGit

TestCase {
    id: testCase

    name: "Buttons"
    width: 600
    height: 400
    visible: true
    when: windowShown

    function init() { mouseMove(testCase, width - 1, height - 1) }
    function cleanup() { Session.reset() }

    Component { id: buttonMaker; Button { text: "Commit 3 files to" } }
    Component { id: iconMaker; IconButton { text: "Diff options"; glyph: "options" } }
    Component { id: linkMaker; LinkButton { text: "Undo" } }
    Component {
        id: splitMaker

        SplitButton {
            text: "Merge"
            menuName: "Other ways to merge"
            menu: Menu {
                title: "Other ways to merge"

                MenuItem { objectName: "squash"; text: "Squash and merge" }
            }
        }
    }
    Component { id: spyMaker; SignalSpy {} }

    function make(maker, properties) {
        const item = createTemporaryObject(maker, testCase, properties ?? {})
        verify(item)
        return item
    }
    function spyOn(target, name) { return make(spyMaker, { target: target, signalName: name }) }

    function test_every_button_is_pressed_by_pointer_and_keys_data() {
        return [{ tag: "Button", maker: buttonMaker }, { tag: "IconButton", maker: iconMaker }, { tag: "LinkButton", maker: linkMaker }]
    }
    function test_every_button_is_pressed_by_pointer_and_keys(data) {
        const button = make(data.maker)
        const clicks = spyOn(button, "clicked")
        mouseClick(button)
        compare(clicks.count, 1)
        // Only who gets the keyboard anew hears by what.
        button.focus = false
        button.forceActiveFocus(Qt.TabFocusReason)
        verify(findChild(button, "focusRing").shown)
        keyClick(Qt.Key_Space)
        keyClick(Qt.Key_Return)
        keyClick(Qt.Key_Enter)
        compare(clicks.count, 4)
        button.enabled = false
        mouseClick(button)
        compare(clicks.count, 4)
        compare(button.Accessible.role, Accessible.Button)
        compare(button.Accessible.name, button.text)
    }

    function test_a_click_shows_no_ring() {
        const button = make(buttonMaker)
        mouseClick(button)
        verify(!findChild(button, "focusRing").shown)
    }

    function test_the_fills_of_a_button() {
        const button = make(buttonMaker)
        const fill = button.background
        verify(Qt.colorEqual(fill.color, Theme.raised))
        compare(fill.border.width, 1)
        button.kind = Button.Primary
        verify(Qt.colorEqual(fill.color, Theme.accentFill))
        mouseMove(button, 5, 5)
        tryVerify(() => Qt.colorEqual(fill.color, Theme.accentFillHover))
        mousePress(button, 5, 5)
        tryVerify(() => Qt.colorEqual(fill.color, Theme.accentFillPress))
        mouseRelease(button, 5, 5)
        button.kind = Button.Danger
        verify(Qt.colorEqual(fill.color, Theme.danger))
        verify(Qt.colorEqual(button.ink, Theme.accentOn))
        button.enabled = false
        verify(Qt.colorEqual(fill.color, Theme.selectionInactive))
        verify(Qt.colorEqual(button.ink, Theme.faint))
    }

    // Qt makes "Alt+D" out of "R&D" in `text`.
    function test_a_branch_name_is_no_alt_key() {
        const button = make(buttonMaker, { subject: "R&D" })
        const clicks = spyOn(button, "clicked")
        compare(findChild(button, "buttonSubject").text, "R&D")
        compare(button.Accessible.name, "Commit 3 files to R&D")
        button.forceActiveFocus()
        keyClick(Qt.Key_D, Qt.AltModifier)
        compare(clicks.count, 0)
    }

    function test_a_long_branch_name_stays_inside() {
        const button = make(buttonMaker, { width: 220, subject: "a-very-long-branch-name-that-has-no-room-on-this-button" })
        const subject = findChild(button, "buttonSubject")
        verify(subject.truncated)
        verify(subject.mapToItem(button, subject.width, 0).x <= button.width - button.rightPadding + 1)
    }

    function test_nothing_is_cut_without_a_width_data() {
        return [{ tag: "100 %", scale: 1.0 }, { tag: "200 %", scale: 2.0 }]
    }
    function test_nothing_is_cut_without_a_width(data) {
        Session.textScale = data.scale
        const button = make(buttonMaker, { subject: "longer-bow", glyph: "arrow-up" })
        waitForRendering(button)
        for (const name of ["buttonText", "buttonSubject"]) {
            const part = findChild(button, name)
            verify(!part.truncated && part.width >= part.implicitWidth, name)
            verify(part.mapToItem(button, part.width, 0).x <= button.width - button.rightPadding + 1, name)
        }
        const plain = make(buttonMaker, { y: 100 })
        verify(plain.implicitWidth > 2 * Theme.space16 + 20 && plain.implicitWidth < button.implicitWidth)
        button.subject = "bow"
        verify(!findChild(button, "buttonSubject").truncated, "after other words too")
    }

    function test_the_pointer_finds_out_why_it_is_off() {
        const button = make(buttonMaker, { enabled: false, reason: "Write a summary first" })
        mouseMove(button, 10, 10)
        tryVerify(() => overlayText() !== null, 3000)
        compare(overlayText().text, "Write a summary first")
        mouseMove(testCase, 500, 350)
        tryVerify(() => overlayText() === null)
    }
    function overlayText() {
        const label = findChild(T.Overlay.overlay, "toolTipText")
        return label && label.visible ? label : null
    }

    function test_a_button_in_a_row_leaves_the_keyboard_alone() {
        const other = make(buttonMaker, { y: 100 })
        const icon = make(iconMaker, { inRow: true })
        const clicks = spyOn(icon, "clicked")
        other.forceActiveFocus()
        mouseClick(icon)
        compare(clicks.count, 1)
        verify(other.activeFocus && !icon.activeFocusOnTab)
    }

    function test_a_disabled_button_says_why() {
        const button = make(buttonMaker, { enabled: false, reason: "Write a summary first", keys: "Ctrl+Enter" })
        compare(button.Accessible.description, "Write a summary first, Ctrl+Enter")
        button.enabled = true
        compare(button.Accessible.description, "Ctrl+Enter")
    }

    function test_sizes_follow_the_text() {
        const button = make(buttonMaker)
        const icon = make(iconMaker)
        compare([button.implicitHeight, icon.implicitHeight, icon.background.height], [32, 32, 28])
        button.small = true
        compare(button.implicitHeight, 28)
        Session.textScale = 2.0
        compare([button.implicitHeight, icon.implicitHeight], [56, 64])
    }

    function test_a_contrast_theme_frames_what_is_under_the_pointer() {
        Session.contrastTheme = true
        const button = make(buttonMaker)
        const veil = findChild(button, "pressFill")
        compare(veil.border.width, 0)
        mouseMove(button, 5, 5)
        tryCompare(veil.border, "width", 2)
        for (const kind of [Button.Ordinary, Button.Primary, Button.Danger]) {
            button.kind = kind
            verify(!Qt.colorEqual(veil.border.color, button.background.color), "seen on its fill")
        }
        const icon = make(iconMaker, { x: 200, active: true })
        compare(icon.background.border.width, 1)
        icon.active = false
        compare(icon.background.border.width, 0)
    }

    function test_a_link_says_that_it_leaves() {
        const link = make(linkMaker, { leaves: true })
        compare(link.Accessible.role, Accessible.Link)
        compare(link.Accessible.description, "Opens in your browser")
        verify(!link.font.underline)
        Preferences.set("underlineLinks", 1)
        verify(link.font.underline, "a setting")
        Preferences.reset()
        verify(!link.font.underline)
        link.underlined = true
        verify(link.font.underline)
    }

    function test_the_arrow_of_a_split_button() {
        const split = make(splitMaker, { y: 20 })
        const clicks = spyOn(split, "clicked")
        const arrow = findChild(split, "splitArrow")
        mouseClick(findChild(split, "splitMain"))
        compare(clicks.count, 1)
        compare(arrow.Accessible.name, "Other ways to merge")
        verify(!split.open)
        mouseClick(arrow)
        tryVerify(() => split.open)
        verify(arrow.Accessible.expanded)
        keyClick(Qt.Key_Escape)
        tryVerify(() => !split.open)
        compare(clicks.count, 1)
    }
    function test_alt_down_opens_the_other_choices() {
        const split = make(splitMaker, { y: 20, mainEnabled: true })
        split.forceActiveFocus(Qt.TabFocusReason)
        keyClick(Qt.Key_Down, Qt.AltModifier)
        tryVerify(() => split.open)
        keyClick(Qt.Key_Escape)
        tryVerify(() => findChild(split, "splitMain").visualFocus)
        split.menuEnabled = false
        keyClick(Qt.Key_Down, Qt.AltModifier)
        verify(!split.open)
    }
}
