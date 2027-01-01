import QtQuick
import QtTest
import AsyaForGit

TestCase {
    id: testCase

    name: "Choices"
    width: 600
    height: 500
    visible: true
    when: windowShown

    function init() { mouseMove(testCase, width - 1, height - 1) }
    function cleanup() { Session.reset() }

    Component { id: boxMaker; CheckBox { text: "Include all" } }
    Component { id: cardMaker; ChoiceCard {} }
    Component { id: switchMaker; Switch { spoken: "Worktrees in the toolbar" } }
    Component {
        id: groupMaker

        ChoiceGroup {
            width: 400
            name: "What to do with your changes"
            choices: [{ text: "Leave them on main", note: "They are put aside." }, { text: "Take them along" }, { text: "Neither" }]
            onAsked: (index) => currentIndex = index
        }
    }
    Component { id: spyMaker; SignalSpy {} }
    Component {
        id: tabsMaker

        Tabs {
            width: 280
            name: "Changes and history"
            tabs: [{ text: "Changes", count: 4 }, { text: "History" }]
            onAsked: (index) => currentIndex = index
        }
    }

    function make(maker, properties) {
        const item = createTemporaryObject(maker, testCase, properties ?? {})
        verify(item)
        return item
    }
    function spyOn(target, name) { return make(spyMaker, { target: target, signalName: name }) }

    function test_a_check_box_asks_and_changes_nothing_itself_data() {
        return [{ tag: "off", from: CheckBox.Off, asks: true }, { tag: "on", from: CheckBox.On, asks: false }, { tag: "half", from: CheckBox.Half, asks: true }]
    }
    function test_a_check_box_asks_and_changes_nothing_itself(data) {
        const box = make(boxMaker, { checkState: data.from })
        const asked = spyOn(box, "asked")
        mouseClick(box)
        box.focus = false
        box.forceActiveFocus(Qt.TabFocusReason)
        verify(findChild(box, "focusRing").shown)
        keyClick(Qt.Key_Space)
        compare(asked.count, 2)
        compare([asked.signalArguments[0][0], asked.signalArguments[1][0]], [data.asks, data.asks])
        compare(box.checkState, data.from)
    }

    function test_a_check_box_is_drawn_and_spoken() {
        const box = make(boxMaker)
        const mark = findChild(box, "checkMark")
        verify(!mark.visible)
        box.checkState = CheckBox.On
        compare(mark.glyph, "check")
        verify(box.Accessible.checked && !box.Accessible.checkStateMixed)
        verify(Qt.colorEqual(findChild(box, "checkBox").color, Theme.controlOn))
        box.checkState = CheckBox.Half
        compare(mark.glyph, "minus")
        verify(!box.Accessible.checked && box.Accessible.checkStateMixed)
        box.onAccent = true
        verify(Qt.colorEqual(findChild(box, "checkBox").border.color, Theme.accentOn))
        compare(box.Accessible.role, Accessible.CheckBox)
        box.enabled = false
        verify(Qt.colorEqual(mark.color, Theme.faint))
    }
    function test_a_check_box_without_words_has_a_name() {
        const box = make(boxMaker, { text: "", spoken: "Include src/fold/paper.rs" })
        compare(box.Accessible.name, "Include src/fold/paper.rs")
        const drawn = findChild(box, "checkBox")
        compare([box.width, box.height, drawn.width, drawn.height], [32, 32, 16, 16])
        compare(drawn.mapToItem(box, 0, 0), Qt.point(8, 8))
        const asked = spyOn(box, "asked")
        mouseClick(box, 1, 1)
        mouseClick(box, 30, 30)
        compare(asked.count, 2)
        Session.textScale = 2.0
        compare([box.width, drawn.width], [64, 32])
    }
    function test_a_check_box_in_a_row_leaves_the_keyboard_alone() {
        const other = make(boxMaker, { y: 100 })
        const box = make(boxMaker, { text: "", spoken: "Include a", inRow: true })
        const asked = spyOn(box, "asked")
        other.forceActiveFocus()
        mouseClick(box)
        compare(asked.count, 1)
        verify(other.activeFocus && !box.activeFocusOnTab)
    }
    function test_words_stay_on_one_line_without_a_width_data() {
        return [{ tag: "100 %", scale: 1.0 }, { tag: "200 %", scale: 2.0 }]
    }
    function test_words_stay_on_one_line_without_a_width(data) {
        Session.textScale = data.scale
        const box = make(boxMaker, { note: "All of them" })
        const card = make(cardMaker, { y: 200, title: "Leave them on R&D", note: "They are put aside." })
        waitForRendering(card)
        for (const words of [findChild(box, "checkTitle"), findChild(card, "cardTitle")]) {
            compare(words.lineCount, 1)
            verify(words.width >= words.implicitWidth && words.width > 20)
        }
        card.note = "A long explanation of what this does. ".repeat(10)
        verify(card.implicitWidth < Theme.noteWidth + 100, "a long note wraps")
    }

    function test_a_switch() {
        const item = make(switchMaker)
        const asked = spyOn(item, "asked")
        const knob = findChild(item, "switchKnob")
        const left = knob.x
        mouseClick(item)
        compare(asked.signalArguments[0][0], true)
        verify(!item.on)
        item.on = true
        tryVerify(() => knob.x > left)
        verify(item.Accessible.checked)
        compare([item.Accessible.role, item.Accessible.name], [Accessible.Switch, "Worktrees in the toolbar"])
        item.focus = false
        item.forceActiveFocus(Qt.TabFocusReason)
        verify(findChild(item, "focusRing").shown)
        keyClick(Qt.Key_Space)
        compare(asked.signalArguments[1][0], false)
        item.enabled = false
        mouseClick(item)
        compare(asked.count, 2)
    }

    function card(group, index) { return group.children[0].children[index] }

    function test_cards_are_one_stop_with_arrows() {
        const group = make(groupMaker)
        group.forceActiveFocus(Qt.TabFocusReason)
        verify(card(group, 0).activeFocus)
        keyClick(Qt.Key_Down)
        compare(group.currentIndex, 1)
        verify(card(group, 1).visualFocus)
        verify(!card(group, 0).activeFocusOnTab)
        keyClick(Qt.Key_Up)
        keyClick(Qt.Key_Up)
        compare(group.currentIndex, 2, "round the end")
    }
    function test_a_card_by_pointer_and_its_words() {
        const group = make(groupMaker)
        const second = card(group, 1)
        mouseClick(second)
        compare(group.currentIndex, 1)
        verify(second.Accessible.checked)
        verify(!card(group, 0).Accessible.checked)
        verify(Qt.colorEqual(second.background.color, Theme.selection))
        compare(card(group, 0).Accessible.role, Accessible.RadioButton)
        compare(card(group, 0).Accessible.description, "They are put aside.")
        compare(second.height, 40)
        verify(card(group, 0).height > second.height)
    }
    function test_cards_beside_each_other() {
        const group = make(groupMaker, { sideBySide: true })
        compare(card(group, 0).y, card(group, 2).y)
        fuzzyCompare(card(group, 0).width, (400 - 2 * Theme.space8) / 3, 0.5)
    }

    function test_tabs() {
        const tabs = make(tabsMaker)
        const first = findChild(tabs, "tab0")
        const second = findChild(tabs, "tab1")
        compare([first.width, first.height], [140, 36])
        compare([first.Accessible.name, second.Accessible.name], ["Changes, 4", "History"])
        verify(first.Accessible.selected && findChild(first, "tabLine").visible)
        mouseClick(second)
        compare(tabs.currentIndex, 1)
        verify(findChild(second, "tabLine").visible && !findChild(first, "tabLine").visible)
        tabs.forceActiveFocus(Qt.TabFocusReason)
        for (const step of [[Qt.Key_Right, 0], [Qt.Key_Left, 1], [Qt.Key_Home, 0], [Qt.Key_End, 1]]) {
            keyClick(step[0])
            compare(tabs.currentIndex, step[1])
        }
        verify(second.visualFocus)
        compare(second.Accessible.role, Accessible.PageTab)
    }
}
