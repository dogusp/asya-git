pragma ComponentBehavior: Bound

import QtQuick
import QtTest
import AsyaForGit

// The dialogs behind "Preview pull request", "Open in another editor…" and "Keyboard shortcuts".
TestCase {
    id: testCase

    name: "Help"
    width: 1100
    height: 760
    visible: true
    when: windowShown

    property var wanted: []

    function cleanup() {
        CheckedOut.reset()
        Session.reset()
        wanted = []
    }

    Connections {
        target: Repository

        function onWanted(dialog, text) { testCase.wanted.push(dialog + " " + text) }
    }
    Component { id: previewMaker; PreviewDialog {} }
    Component { id: editorMaker; EditorDialog {} }
    Component { id: shortcutsMaker; ShortcutsDialog {} }

    function open(maker) {
        const dialog = createTemporaryObject(maker, testCase)
        verify(dialog)
        dialog.show(true)
        tryCompare(dialog, "opened", true)
        waitForRendering(testCase)
        return dialog
    }
    function part(dialog, name) {
        return findChild(dialog.contentItem, name) ?? findChild(dialog.footer, name)
    }

    // --- The pull request before it is begun ---

    function test_the_preview_shows_files_counts_and_whether_it_merges() {
        const dialog = open(previewMaker)
        compare(dialog.title, "Preview pull request")
        compare([part(dialog, "previewBranch").text, part(dialog, "previewCounts").text], ["longer-bow", "3 commits · 2 files"])
        compare(part(dialog, "previewWords").text, "It can be merged without conflicts.")
        const files = part(dialog, "previewFiles")
        compare([files.count, files.currentIndex], [2, 0])
        const row = files.view.itemAtIndex(1)
        compare(findChild(row, "fileName").text, "<b>keel</b>.rs")
        compare(findChild(row, "fileName").textFormat, Text.PlainText)
        verify(row.spoken.includes("in conflict"), "the mark is not the only sign")
    }
    function test_the_keyboard_goes_through_the_files() {
        const dialog = open(previewMaker)
        tryVerify(() => part(dialog, "previewFiles").view.activeFocus)
        keyClick(Qt.Key_Down)
        compare(dialog.preview.current, 1)
        compare(part(dialog, "previewFiles").currentIndex, 1)
    }
    function test_it_goes_into_another_branch() {
        const dialog = open(previewMaker)
        const field = part(dialog, "previewInto")
        field.forceActiveFocus(Qt.TabFocusReason)
        keyClick(Qt.Key_Down)
        tryCompare(field, "open", true)
        const panel = findChild(field, "branchPanel")
        const filter = findChild(panel.contentItem, "pickerFilter")
        tryVerify(() => filter.input.activeFocus)
        for (const letter of "bow")
            keyClick(letter)
        keyClick(Qt.Key_Return)
        tryCompare(field, "open", false)
        verify(CheckedOut.calls.includes("into refs/heads/bow"))
        compare(part(dialog, "pickedBranch").text, "bow")
        compare(part(dialog, "previewWords").text, "1 file conflicts with bow. This can be solved later too.")
        verify(part(dialog, "previewDone").enabled, "a conflict does not keep it from being begun")
        verify(dialog.opened, "Enter in the list is for the list alone")
    }
    function test_the_button_begins_it_at_the_service() {
        const dialog = open(previewMaker)
        compare(part(dialog, "previewDone").text, "Create it at GitHub")
        part(dialog, "previewDone").click()
        compare(CheckedOut.calls, ["begin"])
        tryCompare(dialog, "visible", false)
    }
    function test_without_an_answer_it_says_why() {
        const dialog = open(previewMaker)
        dialog.preview.fail("The branch is not there any more.")
        compare(part(dialog, "dialogProblem").text, "The branch is not there any more.")
        const done = part(dialog, "previewDone")
        compare([done.enabled, done.reason], [false, "It could not be compared"])
        verify(!part(dialog, "previewDiff").visible)
    }

    // --- Another editor ---

    function test_another_editor_than_the_usual_one() {
        const dialog = open(editorMaker)
        verify(!part(dialog, "editorOpen").enabled)
        verify(part(dialog, "editorOpen").reason.length > 0)
        dialog.editors.find(["Boat Editor", "Sail"], 0)
        const list = part(dialog, "editorList")
        compare(list.currentIndex, 1)
        compare(list.view.itemAtIndex(0).spoken, "Boat Editor, the usual one")
        part(dialog, "editorOpen").click()
        compare(CheckedOut.calls, ["open 1"])
        tryCompare(dialog, "visible", false)
    }
    function test_without_an_editor_the_settings_are_near() {
        const dialog = open(editorMaker)
        dialog.editors.find([], -1)
        compare([part(dialog, "editorOpen").enabled, part(dialog, "editorOpen").reason], [false, "No editor was found"])
        part(dialog, "editorSettings").click()
        compare(wanted, ["settings integrations"])
    }

    // --- The keys ---

    function test_all_keys_are_listed_with_their_words() {
        const dialog = open(shortcutsMaker)
        const list = part(dialog, "shortcutsList")
        verify(list.count > 3)
        const row = list.view.itemAtIndex(0)
        compare([findChild(row, "shortcutTitle").text, findChild(row, "shortcutKeys").text], ["New repository", "Ctrl+N"])
        compare(list.view.itemAtIndex(1).spoken, "Larger text, Ctrl++, Ctrl+=")
        verify(part(dialog, "shortcutsMore").visible)
        keyClick(Qt.Key_Escape)
        tryCompare(dialog, "visible", false)
    }
    function test_a_mac_shows_its_own_signs() {
        Session.system = "macos"
        const dialog = open(shortcutsMaker)
        compare(findChild(part(dialog, "shortcutsList").view.itemAtIndex(0), "shortcutKeys").text, "\u2318N")
        verify(!part(dialog, "shortcutsMore").visible)
    }
}
