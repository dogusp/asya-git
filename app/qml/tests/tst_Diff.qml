import QtQuick
import QtTest
import AsyaForGit

TestCase {
    id: testCase

    name: "Diff"
    width: 800
    height: 500
    visible: true
    when: windowShown

    Component {
        id: viewMaker

        DiffView { width: 800; height: 400; spot: "changes" }
    }
    Component {
        id: picturesMaker

        DiffPictures { width: 600; height: 400 }
    }

    function cleanup() {
        Session.reset()
        Commands.reset()
    }
    function make() {
        const view = createTemporaryObject(viewMaker, testCase)
        verify(view)
        waitForRendering(view)
        return view
    }
    function asked(view) {
        const last = view.model.asked
        view.model.asked = []
        return last
    }
    function rowOf(view, index) {
        const row = view.list.itemAtIndex(index)
        verify(row, "row " + index)
        return row
    }
    function numberAt(view) { return Theme.diffChoiceColumn + 10 }
    function codeAt(view, letters) { return Theme.diffChoiceColumn + 2 * rowOf(view, 1).layout.numberWidth + Theme.diffSignColumn + letters * 8 }

    function test_it_shows_the_file_of_its_place() {
        const view = make()
        compare(view.model.spot, "changes")
        compare(findChild(view, "diffFolder").text, "crates/sails/")
        compare(findChild(view, "diffName").text, "mast.rs")
        const added = rowOf(view, 3)
        compare(findChild(added.oldSide, "sign").text, "+")
        compare(findChild(rowOf(view, 2).oldSide, "sign").text, "\u2212")
        verify(!findChild(rowOf(view, 1).oldSide, "sign").visible)
        verify(!findChild(added.oldSide, "number").visible, "an added line has no old number")
        compare(findChild(added.oldSide, "secondNumber").text, "42")
    }

    function test_only_rows_in_sight_are_made() {
        const view = make()
        view.model.fill(5000)
        waitForRendering(view)
        verify(view.list.contentItem.children.length < 80, view.list.contentItem.children.length)
        view.model.goTo(4000, true)
        compare(view.list.currentIndex, 4000)
        verify(view.list.itemAtIndex(4000))
    }

    function test_a_head_shows_more() {
        const view = make()
        const head = rowOf(view, 0)
        verify(!findChild(head, "expandDown").visible)
        mouseClick(findChild(head, "expandUp"))
        compare(asked(view), ["expand 0 up"])
        view.list.currentIndex = 0
        view.list.forceActiveFocus()
        keyClick(Qt.Key_Return)
        compare(asked(view), ["expand 0 all"])
    }

    function test_lines_are_chosen_over_their_numbers() {
        const view = make()
        const top = rowOf(view, 2)
        mousePress(top, numberAt(view), 10)
        mouseMove(top, numberAt(view), 10 + top.height)
        mouseRelease(top, numberAt(view), 10 + top.height)
        compare(asked(view), ["begin 2 0", "move 3", "end"])
        mouseClick(top, 5, 10)
        compare(asked(view), ["toggle 2 true"])
        mouseClick(rowOf(view, 1), numberAt(view), 10)
        compare(asked(view), ["begin 1 0"], "what did not change is no choice")
    }

    function test_a_line_and_a_part_are_discarded_from_the_menu() {
        const view = make()
        asked(view)
        for (const [name, row, wanted] of [["discardLine", 2, "discard 2 false"], ["discardHunk", 3, "discard 3 true"]]) {
            mouseClick(rowOf(view, row), 300, 10, Qt.RightButton)
            const item = findChild(view, name)
            tryVerify(() => item.visible && item.enabled)
            verify(item.danger)
            item.click()
            compare(asked(view).filter(what => what.startsWith("discard")), [wanted])
            tryVerify(() => !item.visible)
        }
        mouseClick(rowOf(view, 1), 300, 10, Qt.RightButton)
        const same = findChild(view, "discardLine")
        tryVerify(() => same.visible)
        verify(!same.enabled, "what did not change is not discarded")
        keyClick(Qt.Key_Escape)
    }
    function test_text_is_selected_and_copied() {
        const view = make()
        const row = rowOf(view, 2)
        mousePress(row, codeAt(view, 4), 10)
        mouseMove(row, codeAt(view, 8), 10 + row.height)
        mouseRelease(row, codeAt(view, 8), 10 + row.height)
        compare(asked(view), ["select 2 4 0 false", "select 3 8 0 true"])
        mouseDoubleClickSequence(row, codeAt(view, 5), 10)
        verify(asked(view).includes("word 2 5 0"))
        keyClick(Qt.Key_C, Qt.ControlModifier)
        keyClick(Qt.Key_A, Qt.ControlModifier)
        compare(asked(view), ["copy", "all"])
    }

    function test_the_keyboard_reaches_everything() {
        const view = make()
        view.list.forceActiveFocus(Qt.TabFocusReason)
        compare(view.list.currentIndex, 0)
        keyClick(Qt.Key_Down)
        keyClick(Qt.Key_Down)
        verify(findChild(rowOf(view, 2), "focusRing").visible)
        keyClick(Qt.Key_Space)
        keyClick(Qt.Key_Space, Qt.ShiftModifier)
        keyClick(Qt.Key_Down, Qt.ShiftModifier)
        keyClick(Qt.Key_Down, Qt.ShiftModifier)
        compare(asked(view), ["toggle 2 false", "toggle 2 true", "rows 2 3 0", "rows 2 4 0"])
        keyClick(Qt.Key_End)
        compare(view.list.currentIndex, view.list.count - 1)
        keyClick(Qt.Key_Home)
        compare(view.list.currentIndex, 0)
    }

    function test_without_a_choice_there_is_no_room_for_one() {
        const view = make()
        view.model.choosable = false
        compare(rowOf(view, 2).layout.choosingWidth, 0)
        view.list.forceActiveFocus(Qt.TabFocusReason)
        keyClick(Qt.Key_Space)
        compare(asked(view), [])
    }

    function test_a_choice_has_a_mark_and_not_colour_alone() {
        const view = make()
        verify(findChild(rowOf(view, 2).oldSide, "choiceMark").visible)
        verify(!findChild(rowOf(view, 3).oldSide, "choiceMark").visible)
        verify(rowOf(view, 2).Accessible.selected && !rowOf(view, 3).Accessible.selected)
        compare(rowOf(view, 2).Accessible.name, "line 42: let sail = 1;")
    }

    function test_beside_each_other() {
        const view = make()
        view.model.sideBySide = true
        view.model.set(2, { columns: 2, otherChange: "added", otherNumber: 42, otherCode: "let sail = 2;", otherPicked: 1, otherLetters: 13 })
        waitForRendering(view)
        const row = rowOf(view, 2)
        verify(row.newSide.visible)
        compare(row.newSide.x, 400)
        mouseClick(row, 400 + numberAt(view), 10)
        compare(asked(view), ["begin 2 1", "end"])
        mouseClick(row, 400 + Theme.diffChoiceColumn + row.layout.numberWidth + Theme.diffSignColumn + 24, 10)
        compare(asked(view), ["select 2 3 1 false"])
    }

    function test_long_lines_move_sideways() {
        const view = make()
        view.model.wraps = false
        view.model.set(1, { code: "x".repeat(400), letters: 400 })
        waitForRendering(view)
        verify(findChild(view, "diffAcross").visible)
        view.list.forceActiveFocus(Qt.TabFocusReason)
        keyClick(Qt.Key_Right)
        const code = findChild(rowOf(view, 1).oldSide, "code")
        verify(code.offset > 0)
        keyClick(Qt.Key_Left)
        compare(code.offset, 0)
        view.model.wraps = true
        verify(!findChild(view, "diffAcross").visible)
    }

    function test_find() {
        const view = make()
        Commands.asked("find")
        verify(view.searching)
        const field = findChild(view, "diffSearch")
        tryVerify(() => field.input.activeFocus)
        keyClick(Qt.Key_S)
        keyClick(Qt.Key_Return)
        compare(asked(view), ["search s 0"])
        compare(findChild(view, "foundWords").text, "", "nothing is said before it is known")
        view.model.answered = true
        compare(findChild(view, "foundWords").text, "Not found")
        view.model.found = 3
        view.model.foundAt = 1
        compare(findChild(view, "foundWords").text, "1 of 3")
        keyClick(Qt.Key_Return)
        keyClick(Qt.Key_Return, Qt.ShiftModifier)
        compare(asked(view), ["on true", "on false"])
        // Another file is shown: what is typed stays, and is looked for there.
        view.model.answered = false
        view.model.found = 0
        compare(findChild(view, "foundWords").text, "")
        keyClick(Qt.Key_Escape)
        verify(view.searching, "first it empties itself")
        keyClick(Qt.Key_Escape)
        verify(!view.searching && view.list.activeFocus)
    }

    function test_the_ways_to_show_it() {
        const view = make()
        mouseClick(findChild(view, "diffOptions"))
        const find = (name) => findChild(view, name) ?? findChild(testCase.Window.window.contentItem, name)
        tryVerify(() => find("sideBySide")?.visible)
        verify(find("wrapLines").marked && !find("sideBySide").marked)
        waitForPolish(testCase.Window.window)
        mouseClick(find("sideBySide"))
        compare(asked(view), ["side true 0"])
    }

    function test_words_where_there_are_no_rows_data() {
        return [
            { tag: "large", state: "large", button: "Show anyway", asks: "anyway" },
            { tag: "missing", state: "missing", button: "Get it", asks: "contents" },
            { tag: "failed", state: "failed", button: "Try again", asks: "again" },
            { tag: "words", state: "words", button: "", asks: "" }
        ]
    }
    function test_words_where_there_are_no_rows(data) {
        const view = make()
        view.model.state = data.state
        view.model.title = "A title"
        view.model.text = "<b>words</b>"
        verify(!view.list.visible)
        compare(findChild(view, "diffTitle").text, "A title")
        compare(findChild(view, "diffText").textFormat, Text.PlainText)
        const button = findChild(view, "diffAction")
        compare(button.visible, data.button.length > 0)
        if (button.visible) {
            compare(button.text, data.button)
            waitForPolish(testCase.Window.window)
            mouseClick(button)
            compare(asked(view), [data.asks])
        }
    }

    function test_notes_and_parts() {
        const view = make()
        view.model.notes = ["Renamed from <i>a</i>"]
        view.model.parts = ["Before", "After"]
        waitForRendering(view)
        compare(findChild(view, "diffNote").text, "Renamed from <i>a</i>")
        mouseClick(findChild(findChild(view, "diffParts"), "tab1"))
        compare(asked(view), ["part 1"])
    }

    function test_a_picture_on_one_side_has_no_ways() {
        const pictures = createTemporaryObject(picturesMaker, testCase)
        verify(!findChild(pictures, "pictureWays").visible)
        pictures.way = DiffPictures.Swipe
        compare(pictures.shownWay, DiffPictures.Beside)
        compare(pictures.address("../secret").startsWith("image://changed/"), true)
        compare(pictures.address(""), "")
    }
}
