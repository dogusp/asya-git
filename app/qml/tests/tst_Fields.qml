import QtQuick
import QtTest
import AsyaForGit

TestCase {
    id: testCase

    name: "Fields"
    width: 600
    height: 500
    visible: true
    when: windowShown

    function init() { mouseMove(testCase, width - 1, height - 1) }
    function cleanup() { Session.reset() }

    Component { id: fieldMaker; TextField { label: "Name"; width: 300 } }
    Component {
        id: areasMaker

        Column {
            property alias area: area
            property alias next: next

            TextArea { id: area; label: "Description"; width: 300 }
            Button { id: next; text: "Next" }
        }
    }
    Component { id: searchMaker; SearchField { width: 300 } }
    Component {
        id: selectMaker

        SelectField {
            width: 300
            label: "Editor"
            choices: [{ text: "Kate" }, { text: "VS Code", note: "Found on this computer" }, { text: "Vim" }, { text: "Zed" }]
            onAsked: (index) => currentIndex = index
        }
    }
    Component {
        id: dialogMaker

        Dialog {
            property alias select: editor

            title: "Editor"
            initialFocusItem: editor

            SelectField { id: editor; width: parent.width; label: "Editor"; choices: [{ text: "Kate" }, { text: "Vim" }] }
        }
    }
    Component { id: spyMaker; SignalSpy {} }

    function make(maker, properties) {
        const item = createTemporaryObject(maker, testCase, properties ?? {})
        verify(item)
        return item
    }
    function spyOn(target, name) { return make(spyMaker, { target: target, signalName: name }) }

    function test_a_field_takes_words() {
        const field = make(fieldMaker, { placeholder: "paper-boats" })
        const edited = spyOn(field, "edited")
        const accepted = spyOn(field, "accepted")
        field.text = "set"
        compare(edited.count, 0, "set by the program")
        field.text = ""
        verify(findChild(field, "fieldPlaceholder").visible)
        mouseClick(field.input)
        verify(field.input.activeFocus)
        verify(findChild(field, "focusRing").shown, "after a click too")
        keyClick("a")
        keyClick(Qt.Key_Return)
        compare([field.text, edited.count, accepted.count], ["a", 1, 1])
        verify(!findChild(field, "fieldPlaceholder").visible)
        compare([field.input.Accessible.role, field.input.Accessible.name], [Accessible.EditableText, "Name"])
        compare(field.input.height, 32)
    }

    function test_what_is_wrong_is_shown_and_said() {
        const field = make(fieldMaker, { note: "What the folder is called" })
        const height = field.implicitHeight
        compare(findChild(field, "fieldWords").text, "What the folder is called")
        field.problem = "A folder with this name exists"
        compare(findChild(field, "fieldWords").text, "A folder with this name exists")
        compare(field.implicitHeight, height)
        verify(Qt.colorEqual(field.input.background.border.color, Theme.negative))
        verify(field.input.Accessible.description.startsWith("A folder with this name exists"))
    }

    function test_a_passphrase_is_hidden() {
        const field = make(fieldMaker, { secret: true, text: "secret", label: "Passphrase" })
        compare(field.input.Accessible.description, "Passphrase")
        compare(field.input.echoMode, TextInput.Password)
        verify(field.input.Accessible.passwordEdit)
        verify(field.input.displayText !== "secret")
    }

    function test_the_menu_of_a_field() {
        const field = make(fieldMaker, { text: "paper" })
        field.selectAll()
        keyClick(Qt.Key_F10, Qt.ShiftModifier)
        tryVerify(() => !field.input.activeFocus)
        compare(field.input.selectedText, "paper", "stays marked")
        // Cut is the first that can be chosen.
        keyClick(Qt.Key_Return)
        compare(field.text, "")
        verify(field.input.activeFocus)
        mouseClick(field.input, 20, 10, Qt.RightButton)
        tryVerify(() => !field.input.activeFocus)
        keyClick(Qt.Key_Escape)
        tryVerify(() => field.input.activeFocus)
    }

    function test_an_area_takes_lines_and_lets_tab_go_on() {
        const parts = make(areasMaker)
        const area = parts.area
        const submitted = spyOn(area, "submitted")
        area.forceActiveFocus()
        keyClick("a")
        keyClick(Qt.Key_Return)
        keyClick("b")
        compare(area.text, "a\nb")
        keyClick(Qt.Key_Return, Qt.ControlModifier)
        compare([submitted.count, area.text], [1, "a\nb"])
        keyClick(Qt.Key_Tab)
        verify(parts.next.visualFocus)
        keyClick(Qt.Key_Backtab)
        verify(area.input.activeFocus)
        verify(area.input.Accessible.multiLine)
        compare(area.input.textFormat, TextEdit.PlainText)
    }
    function test_an_area_to_read_only() {
        const area = make(areasMaker).area
        area.readOnly = true
        area.text = "<b>output</b>"
        area.forceActiveFocus()
        keyClick("x")
        compare(area.text, "<b>output</b>")
        verify(area.input.Accessible.readOnly)
        const other = make(areasMaker).area
        keyClick(Qt.Key_Home)
        keyClick(Qt.Key_Right, Qt.ShiftModifier)
        keyClick(Qt.Key_Right, Qt.ShiftModifier)
        compare(area.input.selectedText, "<b")
        keyClick(Qt.Key_A, Qt.ControlModifier)
        keyClick(Qt.Key_C, Qt.ControlModifier)
        other.forceActiveFocus()
        keyClick(Qt.Key_V, Qt.ControlModifier)
        compare(other.text, "<b>output</b>")
    }

    function test_esc_empties_a_search_first() {
        const field = make(searchMaker)
        const edited = spyOn(field, "edited")
        field.forceActiveFocus()
        keyClick("m")
        const clear = findChild(field, "clearSearch")
        verify(clear.visible)
        keyClick(Qt.Key_Escape)
        compare([field.text, edited.count], ["", 2])
        verify(!clear.visible)
        keyClick("n")
        mouseClick(clear)
        compare(field.text, "")
        verify(field.input.activeFocus)
        verify(field.input.Accessible.searchEdit)
        compare(field.input.Accessible.name, "Filter")
    }
    function test_what_was_found_is_said_after_a_pause() {
        const field = make(searchMaker)
        const said = spyOn(field, "said")
        field.forceActiveFocus()
        field.found = "3 branches"
        field.found = "1 branch"
        tryCompare(said, "count", 1, 3000)
        compare(said.signalArguments[0][0], "1 branch")
    }

    function test_a_choice_by_pointer() {
        const field = make(selectMaker)
        const button = findChild(field, "selectButton")
        compare(findChild(field, "selectValue").text, "Choose…")
        mouseClick(button)
        tryVerify(() => field.open)
        verify(button.Accessible.expanded)
        mouseClick(testCase, 60, button.mapToItem(testCase, 0, button.height).y + Theme.space4 + Theme.menuPadding + Theme.menuRow / 2)
        tryVerify(() => !field.open)
        compare(field.currentIndex, 0)
        compare(findChild(field, "selectValue").text, "Kate")
        verify(button.activeFocus)
    }
    function test_a_choice_by_keys() {
        const field = make(selectMaker, { currentIndex: 0 })
        const button = findChild(field, "selectButton")
        field.forceActiveFocus(Qt.TabFocusReason)
        keyClick(Qt.Key_Down)
        compare(field.currentIndex, 1)
        verify(!field.open)
        keyClick(Qt.Key_Return)
        tryVerify(() => field.open)
        keyClick(Qt.Key_Down)
        compare(field.currentIndex, 1, "only looked at")
        keyClick(Qt.Key_Return)
        tryVerify(() => !field.open)
        compare(field.currentIndex, 2)
        verify(button.visualFocus)
        keyClick(Qt.Key_Return)
        tryVerify(() => field.open)
        keyClick(Qt.Key_Up)
        keyClick(Qt.Key_Escape)
        tryVerify(() => !field.open)
        compare(field.currentIndex, 2)
        compare(button.Accessible.role, Accessible.ComboBox)
        compare(button.Accessible.name, "Editor, Vim")
    }
    function test_letters_choose() {
        const field = make(selectMaker, { currentIndex: 0 })
        field.forceActiveFocus(Qt.TabFocusReason)
        keyClick("v")
        compare(field.currentIndex, 1)
        keyClick("i")
        compare(field.currentIndex, 2)
        compare(field.find("q", 0), -1)
    }
    function test_one_letter_again_and_again_goes_on() {
        const field = make(selectMaker, { currentIndex: 0 })
        field.forceActiveFocus(Qt.TabFocusReason)
        for (const expected of [1, 2, 1]) {
            keyClick("v")
            compare(field.currentIndex, expected)
        }
    }
    function test_a_space_belongs_to_what_is_typed() {
        const field = make(selectMaker, { currentIndex: 0 })
        field.forceActiveFocus(Qt.TabFocusReason)
        for (const key of ["v", "s", " ", "c"])
            keyClick(key)
        compare(field.currentIndex, 1)
        verify(!field.open)
    }
    function test_without_choices_nothing_happens() {
        const field = make(selectMaker, { choices: [] })
        const asked = spyOn(field, "asked")
        compare(field.find("v", -1), -1)
        field.forceActiveFocus(Qt.TabFocusReason)
        for (const key of ["v", Qt.Key_Down, Qt.Key_End, Qt.Key_Return, Qt.Key_Down, Qt.Key_Return])
            keyClick(key)
        compare(asked.count, 0)
        keyClick(Qt.Key_Escape)
        tryVerify(() => !field.open)
    }
    function test_esc_on_a_choice_closes_the_dialog_around_it() {
        const dialog = make(dialogMaker)
        dialog.show(true)
        tryVerify(() => dialog.opened)
        verify(findChild(dialog.contentItem, "selectButton").visualFocus)
        keyClick(Qt.Key_Backspace)
        verify(dialog.visible)
        keyClick(Qt.Key_Escape)
        verify(!dialog.visible)
    }

    function test_fields_grow_with_the_text() {
        const field = make(fieldMaker)
        const select = make(selectMaker)
        Session.textScale = 2.0
        compare(field.input.height, 64)
        compare(findChild(select, "selectButton").height, 64)
    }
}
