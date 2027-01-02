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
        pane.model.placed(0, 0, true)
        tryVerify(() => pane.model.seen.length === 2 && pane.model.seen[0] === 0 && pane.model.seen[1] > 0)
        compare(pane.list.currentIndex, 0)
    }

    function test_a_refresh_leaves_the_view_where_it_is_data() {
        return [{ tag: "refresh", follows: false }, { tag: "the chosen one went", follows: true }]
    }
    function test_a_refresh_leaves_the_view_where_it_is(data) {
        const pane = make(paneMaker)
        for (let number = 0; number < 100; ++number)
            pane.model.append({ ready: true, commitId: "c" + number, summary: "Sail " + number, person: "Mara Lind", picture: "", when: "1 day ago", made: 0, tags: "", notPushed: false, merge: false, picked: false, spoken: "Sail " + number })
        waitForRendering(pane)
        pane.model.placed(50, 0, data.follows)
        compare(pane.list.currentIndex, 0)
        const view = pane.list.view
        compare(view.contentY - view.originY, data.follows ? 0 : 50 * Theme.rowCommit)
    }

    function test_what_runs_keeps_commits_as_they_are() {
        const pane = make(paneMaker)
        pane.model.whyNotRewrite = "Something is running"
        pane.model.whyNotReset = "Something is running"
        pane.model.rearrangeable = false
        mouseClick(pane.list.view.itemAtIndex(2), 20, 20, Qt.RightButton)
        const find = (name) => findChild(pane, name) ?? findChild(testCase.Window.window.contentItem, name)
        tryVerify(() => find("menuReword")?.visible)
        for (const name of ["menuReword", "menuReset"]) {
            verify(!find(name).enabled, name)
            compare(find(name).reason, "Something is running")
        }
        keyClick(Qt.Key_Escape)
    }

    function test_the_page_of_a_commit_needs_a_service() {
        const pane = make(paneMaker)
        Commands.set("view-at-service", { usable: false, reason: "This repository is at no service" })
        mouseClick(pane.list.view.itemAtIndex(2), 20, 20, Qt.RightButton)
        const find = () => findChild(pane, "menuAtService") ?? findChild(testCase.Window.window.contentItem, "menuAtService")
        tryVerify(() => find()?.visible)
        const entry = find()
        verify(!entry.enabled)
        compare(entry.reason, "This repository is at no service")
        keyClick(Qt.Key_Escape)
        Commands.reset()
    }

    function test_the_menu_is_about_its_row() {
        const pane = make(paneMaker)
        waitForPolish(testCase.Window.window)
        mouseClick(pane.list.view.itemAtIndex(2), 20, 20, Qt.RightButton)
        asked(pane)
        keyClick(Qt.Key_R)
        keyClick(Qt.Key_Return)
        const first = asked(pane)
        verify(first.length === 1 && first[0].endsWith("cccccccc"), first)
    }

    function entryOf(pane, row, name) {
        mouseClick(pane.list.view.itemAtIndex(row), 20, 20, Qt.RightButton)
        const find = () => findChild(pane, name) ?? findChild(testCase.Window.window.contentItem, name)
        tryVerify(() => find()?.visible)
        asked(pane)
        return find()
    }
    function test_a_branch_begins_at_the_commit_of_the_menu() {
        const pane = make(paneMaker)
        const entry = entryOf(pane, 2, "menuBranch")
        verify(entry.enabled)
        entry.click()
        compare(asked(pane), ["act branch cccccccc"])
    }
    function test_only_the_newest_commit_is_undone_data() {
        return [
            { tag: "not pushed", notPushed: true, hasRemote: true, usable: true },
            { tag: "pushed", notPushed: false, hasRemote: true, usable: false },
            { tag: "no remote", notPushed: false, hasRemote: false, usable: true }
        ]
    }
    function test_only_the_newest_commit_is_undone(data) {
        const pane = make(paneMaker)
        pane.model.setProperty(0, "notPushed", data.notPushed)
        pane.model.hasRemote = data.hasRemote
        const entry = entryOf(pane, 0, "menuUndo")
        compare(entry.enabled, data.usable)
        if (data.usable) {
            entry.click()
            compare(asked(pane), ["act undo aaaaaaaa"])
        } else {
            compare(entry.reason, "It is at the remote already. It can be reverted")
            keyClick(Qt.Key_Escape)
        }
    }
    function test_an_older_commit_is_not_undone() {
        const pane = make(paneMaker)
        entryOf(pane, 1, "menuBranch")
        const undo = findChild(pane, "menuUndo") ?? findChild(testCase.Window.window.contentItem, "menuUndo")
        verify(!undo.visible)
        keyClick(Qt.Key_Escape)
    }
    function test_a_tag_is_pushed_from_its_commit() {
        const pane = make(paneMaker)
        const entry = entryOf(pane, 2, "menuPushTag")
        verify(entry.enabled && entry.subject.startsWith("v1."))
        pane.model.hasRemote = false
        verify(!entry.enabled)
        compare(entry.reason, "This repository has no remote")
        pane.model.hasRemote = true
        const name = entry.subject
        entry.click()
        compare(asked(pane), ["push tag " + name])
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
        compare(pulled.ids, "aaaaaaaa A longer <b>bow</b>")
        mouseRelease(row, 60, 64)
        tryVerify(() => !pulled.visible)
        const all = asked(pane)
        compare(all[0], "choose 1 0")
        compare(all.length, 2, "it went somewhere: " + all)
        compare(pulled.ids, "", "nothing old stays in it")
    }

    function test_a_pull_that_ends_otherwise_drops_nothing_data() {
        return [
            { tag: "Esc", end: (pane) => keyClick(Qt.Key_Escape) },
            { tag: "another history", end: (pane) => pane.model.placed(0, 0, false) },
            { tag: "other rows", end: (pane) => pane.model.modelReset() }
        ]
    }
    function test_a_pull_that_ends_otherwise_drops_nothing(data) {
        const pane = make(paneMaker)
        const row = pane.list.view.itemAtIndex(1)
        const pulled = findChild(pane.Window.contentItem, "pulledCommits")
        pane.list.view.forceActiveFocus()
        mousePress(row, 60, 20)
        mouseMove(row, 60, 40)
        mouseMove(row, 60, 60)
        verify(pulled.visible)
        data.end(pane)
        verify(!pulled.visible)
        compare(pulled.ids, "")
        mouseMove(row, 60, 64)
        verify(!pulled.visible, "it does not begin again under the same button")
        mouseRelease(row, 60, 64)
        wait(0)
        compare(asked(pane), ["choose 1 0"])
    }

    function test_a_pull_that_is_taken_away_drops_nothing() {
        const pane = make(paneMaker)
        const row = pane.list.view.itemAtIndex(1)
        const pulled = findChild(pane.Window.contentItem, "pulledCommits")
        const pull = findChild(pane, "pullCommits")
        mousePress(row, 60, 20)
        mouseMove(row, 60, 40)
        mouseMove(row, 60, 60)
        verify(pulled.visible)
        // As Qt does it: first it is not active any more, right afterwards it says that it was cancelled.
        pull.activeChanged.connect(() => {
            if (!pull.active)
                pull.stop()
        })
        mouseRelease(row, 60, 60)
        tryVerify(() => !pulled.visible)
        wait(0)
        compare(asked(pane), ["choose 1 0"])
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
        waitForPolish(testCase.Window.window)
        mouseClick(dialog.defaultButton)
        verify(dialog.opened, "it stays until it is done")
        verify(!dialog.defaultButton.enabled && findChild(dialog.contentItem, "messageBusy").visible)
        keyClick(Qt.Key_Escape)
        verify(dialog.opened && dialog.locked, "what is typed is nowhere else")
        const stop = findChild(dialog.footer, "messageCancel")
        compare(stop.text, "Stop")
        mouseClick(stop)
        compare(dialog.message.stops, 1)
        verify(dialog.opened)
        // It failed: what was typed is still here.
        dialog.message.busy = false
        compare(summary.text, "Bow and mast")
        mouseClick(dialog.defaultButton)
        compare(dialog.message.saved, ["Bow and mast", "A mast"])
        dialog.message.finished()
        tryCompare(dialog, "opened", false)
    }

    Component { id: pickMaker; CherryPickDialog {} }
    function pickDialog(start) {
        const dialog = createTemporaryObject(pickMaker, testCase, { start: start })
        dialog.show(true)
        tryCompare(dialog, "opened", true)
        return dialog
    }
    function test_a_cherry_pick_goes_to_the_branch_that_is_marked() {
        const dialog = pickDialog("aaaaaaaa A longer <b>bow</b>\nbbbbbbbb Sails")
        const branches = findChild(dialog.contentItem, "pickBranches").model
        tryVerify(() => findChild(dialog.contentItem, "pickFilter").input.activeFocus)
        // Enter comes right after the letter.
        keyClick(Qt.Key_B)
        keyClick(Qt.Key_Return)
        compare(branches.asked, ["filter b", "pick refs/heads/bow aaaaaaaa A longer <b>bow</b>\nbbbbbbbb Sails"])
        tryCompare(dialog, "opened", false)
    }
    function test_a_branch_that_is_refused_keeps_the_dialog() {
        const dialog = pickDialog("aaaaaaaa Sails")
        const branches = findChild(dialog.contentItem, "pickBranches").model
        tryVerify(() => findChild(dialog.contentItem, "pickFilter").input.activeFocus)
        branches.refuses = true
        keyClick(Qt.Key_B)
        keyClick(Qt.Key_Return)
        verify(dialog.opened && dialog.problem.length > 0)
        branches.refuses = false
        keyClick(Qt.Key_O)
        compare(dialog.problem, "")
        keyClick(Qt.Key_Return)
        tryCompare(dialog, "opened", false)
    }
    function test_a_cherry_pick_without_a_branch_goes_nowhere() {
        const dialog = pickDialog("aaaaaaaa Sails")
        const branches = findChild(dialog.contentItem, "pickBranches").model
        tryVerify(() => findChild(dialog.contentItem, "pickFilter").input.activeFocus)
        keyClick(Qt.Key_X)
        keyClick(Qt.Key_Return)
        compare(branches.asked, ["filter x"])
        verify(dialog.opened && !dialog.defaultButton.enabled)
        dialog.close()
    }
    function test_a_cherry_pick_names_its_commits() {
        const dialog = pickDialog(["a", "b", "c", "d", "e", "f", "g"].map(id => id.repeat(8) + " Sail <i>" + id + "</i>").join("\n"))
        const first = findChild(dialog.contentItem, "pickSummary")
        compare(first.text, "Sail <i>a</i>")
        compare(first.textFormat, Text.PlainText)
        compare(findChild(dialog.contentItem, "pickMore").text, "and 2 more")
        dialog.close()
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

    // Rust has one signal for all that it shows: it says "other" and "key" too when only the rows are others.
    function test_what_is_looked_for_stays_while_rows_are_found() {
        const pane = make(paneMaker)
        const search = findChild(pane, "commitSearch")
        search.input.forceActiveFocus()
        keyClick(Qt.Key_B)
        pane.compare()
        pane.model.otherChanged()
        Repository.keyChanged()
        compare(search.text, "b")
        verify(pane.choosing)
        pane.model.other = "bow"
        compare(search.text, "")
    }

    function test_another_commit_is_read_from_its_beginning() {
        const view = make(viewMaker)
        view.model.body = "It cuts the waves.\n".repeat(200)
        waitForRendering(view)
        const words = findChild(view, "commitHead")
        words.contentY = 50
        view.model.commitIdChanged()
        compare(words.contentY, 50)
        view.model.commitId = "ccccccccdddd"
        compare(words.contentY, 0)
    }

    function test_a_branch_to_compare_with() {
        const pane = make(paneMaker)
        const branches = findChild(pane, "compareBranches")
        verify(!branches.visible)
        pane.compare()
        verify(branches.visible && !pane.list.visible)
        keyClick(Qt.Key_Down)
        keyClick(Qt.Key_Return)
        compare(branches.model.asked, ["choose refs/heads/trunk"])
        verify(!branches.visible && pane.list.visible)
        // Enter comes right after the letter.
        pane.compare()
        keyClick(Qt.Key_B)
        keyClick(Qt.Key_Return)
        compare(branches.model.asked[1], "filter b")
        compare(branches.model.asked[2], "choose refs/heads/bow")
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
