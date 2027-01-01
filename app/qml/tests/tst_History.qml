import QtQuick
import QtQuick.Window
import QtTest
import AsyaForGit

TestCase {
    id: testCase

    name: "History"
    width: 900
    height: 600
    visible: true
    when: windowShown

    Component {
        id: paneMaker

        HistoryPane { width: 280; height: 600 }
    }
    Component {
        id: viewMaker

        CommitView { width: 880; height: 600 }
    }

    function cleanup() {
        Session.reset()
        Shell.reset()
        Repository.reset()
        WindowFrame.reset()
    }
    function make(maker) {
        const item = createTemporaryObject(maker, testCase)
        verify(item)
        waitForRendering(item)
        return item
    }
    function asked(pane) {
        const all = pane.model.asked
        pane.model.asked = []
        return all
    }

    function test_rows_say_who_and_when() {
        const pane = make(paneMaker)
        const first = pane.list.view.itemAtIndex(0)
        compare(findChild(first, "commitSummary").text, "A longer <b>bow</b>")
        compare(findChild(first, "commitSummary").textFormat, Text.PlainText)
        compare(findChild(first, "commitBy").text, "Mara Lind · 4 minutes ago")
        verify(findChild(first, "commitNotPushed").visible)
        verify(!findChild(first, "commitTag").visible)
        verify(first.chosen)
        const second = pane.list.view.itemAtIndex(1)
        verify(!findChild(second, "commitNotPushed").visible)
        compare(findChild(second, "commitBy").text, "Ilse Ek · 2 hours ago · merge")
        compare(findChild(pane.list.view.itemAtIndex(2), "commitTag").text, "v1.2")
        compare(pane.list.view.itemAtIndex(3).Accessible.name, "Reading this commit")
    }

    function test_rows_are_chosen_by_mouse_and_keys() {
        const pane = make(paneMaker)
        mouseClick(pane.list.view.itemAtIndex(1))
        compare(asked(pane), ["choose 1 0"])
        keyClick(Qt.Key_Down, Qt.ShiftModifier)
        compare(asked(pane), ["choose 2 2"])
    }

    function test_it_says_what_is_in_sight() {
        const pane = make(paneMaker)
        pane.model.placed(0, 0)
        tryVerify(() => pane.model.seen.length === 2 && pane.model.seen[0] === 0 && pane.model.seen[1] > 0)
        compare(pane.list.currentIndex, 0)
    }

    function test_the_menu_is_about_its_row() {
        const pane = make(paneMaker)
        mouseClick(pane.list.view.itemAtIndex(2), 20, 20, Qt.RightButton)
        asked(pane)
        keyClick(Qt.Key_R)
        keyClick(Qt.Key_Return)
        const first = asked(pane)
        verify(first.length === 1 && first[0].endsWith("cccccccc"), first)
    }

    function test_commits_are_moved_by_keys() {
        const pane = make(paneMaker)
        mouseClick(pane.list.view.itemAtIndex(1))
        asked(pane)
        keyClick(Qt.Key_Up, Qt.AltModifier)
        keyClick(Qt.Key_Down, Qt.AltModifier)
        compare(asked(pane), ["shift -1", "shift 1"])
        pane.model.rearrangeable = false
        keyClick(Qt.Key_Up, Qt.AltModifier)
        compare(asked(pane), [])
    }

    function test_commits_are_dropped_on_and_between() {
        const pane = make(paneMaker)
        pane.list.dropped(2, ListPane.On, null)
        pane.list.dropped(2, ListPane.Before, null)
        pane.list.dropped(2, ListPane.After, null)
        compare(asked(pane), ["onto 2", "before 2", "before 3"])
    }

    function test_a_commit_is_pulled() {
        const pane = make(paneMaker)
        const row = pane.list.view.itemAtIndex(1)
        const pulled = findChild(pane.Window.contentItem, "pulledCommits")
        mousePress(row, 60, 20)
        mouseMove(row, 60, 40)
        mouseMove(row, 60, 60)
        mouseMove(row, 60, 64)
        verify(pulled.visible)
        compare(pulled.ids, "aaaaaaaa")
        mouseRelease(row, 60, 64)
        verify(!pulled.visible)
        const all = asked(pane)
        compare(all[0], "choose 1 0")
        compare(all.length, 2, "it went somewhere: " + all)
    }

    Component { id: messageMaker; CommitMessageDialog {} }
    function test_the_message_of_what_becomes_one() {
        const dialog = createTemporaryObject(messageMaker, testCase)
        dialog.show(true)
        tryCompare(dialog, "opened", true)
        const summary = findChild(dialog.contentItem, "messageSummary")
        compare(summary.text, "A longer bow")
        verify(findChild(dialog.contentItem, "messagePushed").visible)
        summary.text = "  "
        verify(!dialog.defaultButton.enabled)
        summary.text = "Bow and mast"
        mouseClick(dialog.defaultButton)
        tryCompare(dialog, "opened", false)
    }

    function test_it_says_where_it_stopped() {
        const pane = make(paneMaker)
        verify(!findChild(pane, "historyCut").visible)
        pane.model.limited = true
        verify(findChild(pane, "historyCut").visible)
    }

    function test_searching_waits_for_the_end_of_typing() {
        const pane = make(paneMaker)
        const search = findChild(pane, "commitSearch")
        search.input.forceActiveFocus()
        keyClick(Qt.Key_B)
        keyClick(Qt.Key_O)
        compare(asked(pane), [])
        tryVerify(() => pane.model.asked.length === 1)
        compare(asked(pane), ["look bo"])
    }

    function test_a_branch_to_compare_with() {
        const pane = make(paneMaker)
        const branches = findChild(pane, "compareBranches")
        verify(!branches.visible)
        pane.compare()
        verify(branches.visible && !pane.list.visible)
        keyClick(Qt.Key_Down)
        keyClick(Qt.Key_Return)
        compare(branches.model.asked, ["choose 0"])
        verify(!branches.visible && pane.list.visible)
        pane.compare()
        keyClick(Qt.Key_Escape)
        verify(!branches.visible && pane.list.view.activeFocus)
    }

    function test_the_window_asks_to_compare() {
        const pane = make(paneMaker)
        let taken = 0
        pane.compareTaken.connect(() => taken += 1)
        pane.compareWanted = true
        tryCompare(pane, "choosing", true)
        compare(taken, 1)
    }

    function test_passing_by_with_tab_keeps_the_commits() {
        const pane = make(paneMaker)
        findChild(pane, "compareBranch").input.forceActiveFocus(Qt.TabFocusReason)
        verify(pane.list.visible)
        keyClick(Qt.Key_Tab)
        verify(findChild(pane, "commitSearch").input.activeFocus)
    }

    function test_comparing_ends_in_a_merge() {
        const pane = make(paneMaker)
        verify(!findChild(pane, "mergeBranch").visible)
        pane.model.comparing = true
        pane.model.other = "bow"
        pane.model.behind = 3
        pane.model.foresight = "3 commits from bow, no conflicts."
        pane.model.mergeable = true
        waitForRendering(pane)
        compare(findChild(pane, "foresight").text, "3 commits from bow, no conflicts.")
        mouseClick(findChild(pane, "mergeBranch"))
        mouseClick(findChild(findChild(pane, "compareSides"), "tab1"))
        mouseClick(findChild(pane, "endComparing"))
        compare(asked(pane), ["merge", "side 1", "end"])
    }

    function test_why_there_is_nothing() {
        const pane = make(paneMaker)
        pane.model.clear()
        const words = findChild(pane.list, "emptyText")
        compare(words.text, "No commits yet")
        pane.model.text = "The folder is gone."
        pane.model.state = "failed"
        compare(words.text, "The folder is gone.")
    }

    function test_the_commit_and_its_files() {
        const view = make(viewMaker)
        compare(findChild(view, "commitTitle").text, "A longer <b>bow</b>")
        compare(findChild(view, "commitBody").text, "It cuts the waves.")
        compare(findChild(view, "commitOthers").text, "With Ilse Ek")
        compare(findChild(view, "commitFiles").text, "2 changed files")
        compare(findChild(view, "commitAdded").text, "+3")
        mouseClick(findChild(view, "commitId"))
        compare(Shell.copied, "aaaaaaaabbbb")
        mouseClick(view.list.view.itemAtIndex(1))
        compare(view.model.current, 1)
        verify(findChild(view, "commitDiff").visible)
    }

    function test_commits_apart_have_no_diff() {
        const view = make(viewMaker)
        view.model.state = "apart"
        view.model.summary = "2 commits chosen"
        compare(findChild(view, "commitNothing").text, "2 commits chosen")
        verify(!findChild(view, "commitDiff").visible && !view.list.visible)
    }

    function test_the_list_of_files_gets_wider() {
        const view = make(viewMaker)
        findChild(view, "commitFilesEdge").forceActiveFocus(Qt.TabFocusReason)
        keyClick(Qt.Key_Right)
        compare(WindowFrame.calls[WindowFrame.calls.length - 1], "pane commitFiles 260")
    }
}
