pragma ComponentBehavior: Bound

import QtQuick
import QtTest
import AsyaForGit

// The tab "Changes": its list, the box for the next commit, what is put aside, and the page for when nothing changed.
TestCase {
    id: testCase

    name: "Changes"
    width: 1000
    height: 760
    visible: true
    when: windowShown

    function cleanup() {
        ChangeList.reset()
        CommitBox.reset()
        CheckedOut.reset()
        Mentions.leave()
        Stashed.reset()
        AtService.reset()
        RemoteButton.reset()
        Commands.reset()
        Shell.reset()
    }

    Component { id: paneMaker; ChangesPane { width: 280; height: 740 } }
    Component { id: pageMaker; ChangesPage { width: 700; height: 740 } }
    Component { id: pastMaker; Item {} }
    Component { id: sidebarMaker; RepositorySidebar { width: 280; height: 740; onAsked: (name) => tab = name } }

    function make(maker, properties) {
        const item = createTemporaryObject(maker, testCase, properties ?? {})
        verify(item)
        waitForRendering(item)
        return item
    }

    // --- The list ---

    function test_names_are_plain_text_and_are_read_out() {
        const list = findChild(make(paneMaker), "changeList")
        compare(list.count, 3)
        const row = list.view.itemAtIndex(1)
        compare(findChild(row, "changeName").text, "<b>keel</b>.rs")
        compare(findChild(row, "changeName").textFormat, Text.PlainText)
        compare(row.spoken, "src/<b>keel</b>.rs, renamed, before: src/old.rs, partly included")
        compare(findChild(row, "changeBox").checkState, CheckBox.Half)
    }
    function test_a_long_name_stays_in_its_row() {
        const list = findChild(make(paneMaker), "changeList")
        const name = findChild(list.view.itemAtIndex(2), "changeName")
        verify(name.truncated)
        verify(name.mapToItem(list, name.width, 0).x < list.width)
    }
    function test_rows_are_chosen_and_included_by_key() {
        const list = findChild(make(paneMaker), "changeList")
        list.currentIndex = 0
        list.view.forceActiveFocus(Qt.TabFocusReason)
        keyClick(Qt.Key_Down)
        keyClick(Qt.Key_Down, Qt.ShiftModifier)
        keyClick(Qt.Key_Space)
        keyClick(Qt.Key_A, Qt.ControlModifier)
        compare(ChangeList.calls, ["choose 1 " + ListPane.Only, "choose 2 " + ListPane.Range, "toggle 2", "choose all"])
    }
    function test_a_click_on_the_box_does_not_choose_the_row() {
        const list = findChild(make(paneMaker), "changeList")
        mouseClick(findChild(list.view.itemAtIndex(2), "changeBox"))
        compare(ChangeList.calls, ["include 2 true"])
    }
    function test_the_box_over_the_list_is_for_all() {
        findChild(make(paneMaker), "includeAll").click()
        compare(ChangeList.calls, ["include all true"])
    }
    function test_the_menu_is_about_the_files_it_was_opened_for() {
        const pane = make(paneMaker)
        const list = findChild(pane, "changeList")
        list.currentIndex = 0
        list.view.forceActiveFocus(Qt.TabFocusReason)
        ChangeList.selected = 2
        keyClick(Qt.Key_Menu)
        const find = () => findChild(pane, "menuDiscard") ?? findChild(testCase.Window.window.contentItem, "menuDiscard")
        tryVerify(() => find()?.visible)
        const entry = find()
        compare(entry.text, "Discard the changes of 2 files…")
        // One of them is clean by now.
        ChangeList.selected = 1
        ChangeList.shownChanged()
        compare(entry.text, "Discard the changes of 2 files…")
        entry.click()
        compare(ChangeList.calls, ["menu of 2", "discard"])
    }
    function openMenu(files) {
        const pane = make(paneMaker)
        const list = findChild(pane, "changeList")
        list.currentIndex = 0
        list.view.forceActiveFocus(Qt.TabFocusReason)
        ChangeList.selected = files
        keyClick(Qt.Key_Menu)
        const find = (name) => findChild(pane, name) ?? findChild(testCase.Window.window.contentItem, name)
        tryVerify(() => find("menuInclude")?.visible)
        return find
    }
    function test_the_menu_includes_and_leaves_out() {
        const find = openMenu(2)
        compare([find("menuInclude").text, find("menuExclude").text], ["Include these files", "Leave these files out"])
        ChangeList.menuTick = CheckBox.On
        verify(!find("menuInclude").enabled && find("menuExclude").enabled)
        compare(find("menuInclude").reason, "All of them are included")
        ChangeList.menuTick = CheckBox.Off
        verify(find("menuInclude").enabled && !find("menuExclude").enabled)
        find("menuInclude").click()
        compare(ChangeList.calls, ["menu of 2", "include those true"])
    }
    function test_files_are_kept_in_git_lfs() {
        const find = openMenu(1)
        compare([find("menuKeepLarge").text, find("menuKeepEnding").subject], ["Keep this file in Git LFS", ".rs"])
        ChangeList.canKeepLarge = false
        for (const name of ["menuKeepLarge", "menuKeepEnding"]) {
            verify(!find(name).enabled, name)
            compare(find(name).reason, "Git LFS keeps only files that are there, and no submodules")
        }
        ChangeList.canKeepLarge = true
        find("menuKeepEnding").click()
        compare(ChangeList.calls, ["menu of 1", "keep large ending"])
    }
    function test_an_ending_is_kept_for_one_file() {
        const find = openMenu(2)
        verify(find("menuKeepLarge").enabled && !find("menuKeepEnding").enabled)
        compare(find("menuKeepEnding").reason, "Choose one file")
        find("menuKeepLarge").click()
        compare(ChangeList.calls, ["menu of 2", "keep large files"])
    }
    function test_the_paths_of_several_are_copied() {
        const find = openMenu(2)
        compare([find("menuCopyPath").text, find("menuCopyPath").enabled], ["Copy the paths", true])
        find("menuCopyPath").click()
        compare(Shell.copied, "/boats/lamp/src/bow.rs")
    }
    function test_a_path_that_can_not_be_copied_leaves_the_clipboard() {
        ChangeList.nowhere = true
        Shell.copied = "what was there"
        openMenu(1)("menuCopyPath").click()
        compare(Shell.copied, "what was there")
    }
    function test_it_is_filtered_by_what_is_typed() {
        const pane = make(paneMaker)
        Commands.asked("filter-changes")
        tryVerify(() => findChild(pane, "changeFilter").input.activeFocus)
        keyClick(Qt.Key_B)
        compare(ChangeList.calls, ["filter b false false false false"])
    }

    // --- The next commit ---

    function test_a_commit_is_made_by_button_and_by_key() {
        ChangeList.hidden = 2
        const pane = make(paneMaker)
        const button = findChild(pane, "commitButton")
        verify(!button.enabled)
        compare(button.reason, "Write a summary first")
        Commands.asked("go-to-summary")
        tryVerify(() => findChild(pane, "commitSummary").input.activeFocus)
        keyClick(Qt.Key_Return, Qt.ControlModifier)
        compare(CommitBox.calls, [])
        keyClick(Qt.Key_B)
        compare(CommitBox.draft, ["b", ""])
        verify(button.enabled)
        keyClick(Qt.Key_Return, Qt.ControlModifier)
        mouseClick(button)
        compare(CommitBox.calls, ["commit 2", "commit 2"])
    }
    function test_the_draft_is_there_again() {
        CommitBox.draft = ["Longer bow", "It was short."]
        const pane = make(paneMaker)
        compare([findChild(pane, "commitSummary").text, findChild(pane, "commitDescription").text], ["Longer bow", "It was short."])
        CommitBox.filled("", "")
        compare(findChild(pane, "commitSummary").text, "")
    }
    function test_co_authors_come_and_go() {
        const pane = make(paneMaker)
        findChild(pane, "coAuthorAdd").click()
        const field = findChild(pane, "coAuthorField")
        verify(field.visible)
        field.text = "Mara"
        field.accepted()
        compare(field.problem, "Write it as Name <address>")
        field.text = "Mara Lind <mara@example.org>"
        field.accepted()
        compare([field.text, field.problem, CommitBox.coAuthors.length], ["", "", 1])
        findChild(pane, "coAuthorRemove0").click()
        compare(CommitBox.coAuthors.length, 0)
    }
    function test_a_co_author_who_was_only_typed_goes_into_the_commit() {
        const pane = make(paneMaker)
        CommitBox.typed("Longer bow", "")
        findChild(pane, "coAuthorAdd").click()
        const field = findChild(pane, "coAuthorField")
        field.text = "Mara"
        findChild(pane, "commitButton").click()
        compare(CommitBox.calls, [], "it would be made without her")
        compare(field.problem, "Write it as Name <address>")
        field.text = "Mara Lind <mara@example.org>"
        findChild(pane, "commitButton").click()
        compare([CommitBox.coAuthors.length, CommitBox.calls.length], [1, 1])
    }
    function test_who_was_only_typed_does_not_go_into_another_repository() {
        const pane = make(paneMaker)
        findChild(pane, "coAuthorAdd").click()
        const field = findChild(pane, "coAuthorField")
        field.text = "Mara Lind <mara@example.org>"
        CommitBox.another()
        CommitBox.typed("Longer bow", "")
        verify(!field.visible)
        findChild(pane, "commitButton").click()
        compare([field.text, CommitBox.coAuthors.length, CommitBox.calls.length], ["", 0, 1])
    }
    function typed(pane, letters) {
        for (const letter of letters)
            keyClick(letter)
        tryVerify(() => findChild(pane, "suggestions").visible)
    }
    function test_people_are_suggested_and_taken_by_key() {
        const pane = make(paneMaker)
        const summary = findChild(pane, "commitSummary")
        summary.input.forceActiveFocus(Qt.TabFocusReason)
        typed(pane, "by @m")
        compare(findChild(findChild(findChild(pane, "suggestions").contentItem, "suggestion1"), "suggestionDetail").textFormat, Text.PlainText)
        keyClick(Qt.Key_Up)
        keyClick(Qt.Key_Return)
        compare(summary.text, "by @tove ", "up from the text goes to the last one")
        compare(CommitBox.draft, ["by @tove ", ""])
        tryVerify(() => !findChild(pane, "suggestions").visible)
        verify(summary.input.activeFocus)
    }
    function test_a_late_answer_keeps_what_was_chosen() {
        const pane = make(paneMaker)
        const summary = findChild(pane, "commitSummary")
        summary.input.forceActiveFocus(Qt.TabFocusReason)
        typed(pane, "@m")
        keyClick(Qt.Key_Down)
        Mentions.names = ["tove", "mara"]
        Mentions.details = ["Tove", "Mara Lind"]
        Mentions.inserts = ["@tove", "@mara"]
        Mentions.shownChanged()
        keyClick(Qt.Key_Return)
        compare(summary.text, "@mara ")
        typed(pane, "@t")
        keyClick(Qt.Key_Down)
        Mentions.inserts = ["@odd", "@even"]
        Mentions.shownChanged()
        keyClick(Qt.Key_Return)
        compare(summary.text, "@mara @t", "one that is gone is not chosen any more")
    }
    function test_suggestions_are_not_in_the_way() {
        const pane = make(paneMaker)
        const area = findChild(pane, "commitDescription")
        findChild(pane, "commitSummary").text = "Mast"
        area.input.forceActiveFocus(Qt.TabFocusReason)
        typed(pane, "@m")
        keyClick(Qt.Key_Return)
        compare(area.text, "@m\n", "nothing was chosen")
        keyClick(Qt.Key_Backspace)
        tryVerify(() => findChild(pane, "suggestions").visible)
        keyClick(Qt.Key_Down)
        keyClick(Qt.Key_Escape)
        verify(!findChild(pane, "suggestions").visible)
        keyClick(Qt.Key_Return, Qt.ControlModifier)
        compare(CommitBox.calls, ["commit 0"])
        compare(area.text, "@m")
    }
    function test_a_suggestion_is_taken_with_the_pointer() {
        const pane = make(paneMaker)
        findChild(pane, "coAuthorAdd").click()
        typed(pane, "@m")
        waitForPolish(testCase.Window.window)
        mouseClick(findChild(findChild(pane, "suggestions").contentItem, "suggestion0"))
        compare(findChild(pane, "coAuthorField").text, "Mara Lind <mara@example.org>")
        keyClick(Qt.Key_Return)
        compare(CommitBox.coAuthors, ["Mara Lind <mara@example.org>"])
    }
    function test_warnings_and_the_last_commit_are_shown() {
        CommitBox.warnings = ["main is protected, so these commits can't be pushed to it. Make a branch for them."]
        CommitBox.lastSummary = "Longer bow"
        CommitBox.lastWhen = "2 minutes ago"
        const pane = make(paneMaker)
        verify(findChild(pane, "commitWarning0").visible)
        mouseClick(findChild(pane, "commitUndo"))
        compare(CommitBox.calls, ["undo"])
    }
    function test_what_waits_can_be_given_up() {
        CommitBox.waiting = true
        mouseClick(findChild(make(paneMaker), "commitGiveUp"))
        compare(CommitBox.calls, ["give up"])
    }
    function test_the_button_leads_to_the_conflicts_while_there_are_some() {
        CommitBox.waiting = true
        CommitBox.words = "Go on with the merge"
        CommitBox.reason = "1 file still has a conflict"
        CheckedOut.stuck = "1 file still has a conflict"
        const button = findChild(make(paneMaker), "commitButton")
        const wanted = createTemporaryQmlObject("import QtTest; SignalSpy { signalName: 'wanted' }", this)
        wanted.target = Repository
        compare(button.text, "Solve conflicts…")
        mouseClick(button)
        compare(wanted.signalArguments.map((of) => of[0]), ["solve-conflicts"])
        compare(CommitBox.calls, [])
        CommitBox.reason = CheckedOut.stuck = ""
        compare(button.text, "Go on with the merge")
        mouseClick(button)
        compare(CommitBox.calls, ["commit 0"])
    }
    function test_in_a_low_window_the_button_stays_in_sight() {
        CommitBox.warnings = ["One.", "Two.", "Three.", "Four."]
        const pane = make(paneMaker, { height: 360 })
        const button = findChild(pane, "commitButton")
        verify(button.mapToItem(pane, 0, button.height).y <= pane.height)
        verify(findChild(pane, "changeList").height >= 2 * Theme.rowFile)
    }

    // --- The tabs ---

    function test_the_other_tab_is_made_when_it_is_wanted() {
        const sidebar = make(sidebarMaker, { history: pastMaker })
        const past = findChild(sidebar, "historyPlace")
        verify(!past.active)
        findChild(sidebar, "commitSummary").text = "Longer bow"
        findChild(sidebar, "sidebarTabs").asked(1)
        verify(past.active && past.visible && !findChild(sidebar, "changesPane").visible)
        findChild(sidebar, "sidebarTabs").asked(0)
        compare(findChild(sidebar, "commitSummary").text, "Longer bow")
    }

    // --- Beside the list ---

    function test_the_page_shows_what_there_is() {
        const page = make(pageMaker)
        compare(page.shows, "diff")
        ChangeList.selected = 3
        compare(findChild(page, "changesWords").text, "3 files selected")
        ChangeList.clean = true
        compare(page.shows, "nothing")
        Stashed.show(true)
        compare(page.shows, "stash")
    }
    function test_the_most_useful_step_is_the_first() {
        ChangeList.clean = true
        const page = make(pageMaker)
        verify(!findChild(page, "stepRemote").visible)
        const pull = findChild(page, "stepPull")
        verify(pull.wanted && !findChild(page, "stepEditor").wanted)
        Commands.set("pull-request", { usable: false, reason: "This is the default branch" })
        verify(!pull.visible && findChild(page, "stepEditor").wanted)
        RemoteButton.kind = "push"
        RemoteButton.action = "Push origin"
        RemoteButton.usable = true
        const step = findChild(page, "stepRemote")
        verify(step.visible && step.wanted && !findChild(page, "stepEditor").wanted)
        RemoteButton.kind = "push-tags"
        compare(step.title, "Send your new tags")
        findChild(step, "stepButton").click()
        compare(RemoteButton.calls, ["press"])
    }
    function test_the_pages_at_the_service_are_steps() {
        ChangeList.clean = true
        const page = make(pageMaker)
        const pull = findChild(page, "stepPull")
        compare(pull.title, "Begin a pull request")
        AtService.pull = "#12 <b>Longer bow</b>"
        compare([pull.title, pull.text], ["See how your pull request stands", "#12 <b>Longer bow</b>"])
        findChild(pull, "stepButton").click()
        findChild(findChild(page, "stepService"), "stepButton").click()
        compare(Commands.ran, ["pull-request", "view-at-service"])
        Commands.set("view-at-service", { usable: false })
        verify(!findChild(page, "stepService").visible)
    }
    function test_an_address_that_the_service_does_not_know_can_be_changed() {
        const pane = make(paneMaker)
        const button = findChild(pane, "commitIdentity")
        verify(!button.visible)
        CommitBox.unknownAddress = true
        verify(button.visible)
        compare(button.text, "Use another address…")
    }
    function test_what_hooks_say_is_shown() {
        const pane = make(paneMaker)
        const said = findChild(pane, "hookLines")
        verify(!said.visible)
        CommitBox.hookRuns = true
        CommitBox.hookLines = ["Looking at the sails", "<b>1 hole</b>"]
        verify(said.visible && said.readOnly)
        compare([said.label, said.text], ["The hooks say", "Looking at the sails\n<b>1 hole</b>"])
        CommitBox.hookRuns = false
        compare(said.label, "The hooks said, and the commit was not made")
    }
    function test_what_is_put_aside_comes_back_or_goes() {
        Stashed.there = true
        Stashed.show(true)
        const page = make(pageMaker)
        mouseClick(findChild(page, "stashRestore"))
        mouseClick(findChild(page, "stashDiscard"))
        compare(Stashed.calls, ["restore", "discard"])
        Stashed.inTheWay = "bow.rs has changes here too."
        verify(!findChild(page, "stashRestore").enabled && findChild(page, "stashInTheWay").visible)
        findChild(page, "stashClose").click()
        verify(!Stashed.shown)
    }
}
