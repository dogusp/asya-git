import QtQuick
import QtQuick.Window
import QtTest
import AsyaForGit

// The foldouts for branches, pull requests and worktrees, and the dialogs that belong to them.
TestCase {
    id: testCase

    name: "Branches"
    width: 1000
    height: 760
    visible: true
    when: windowShown

    property var wanted: []

    function init() {
        mouseMove(testCase, width - 1, height - 1)
        wanted = []
    }
    function cleanup() {
        CheckedOut.reset()
        Commands.reset()
        Repository.reset()
    }

    Connections {
        target: Repository

        function onWanted(dialog, text) { testCase.wanted.push(dialog + " " + text) }
    }
    Item { id: toolbarButton; width: 280; height: 52 }
    Component { id: branchesMaker; BranchesFoldout { button: toolbarButton } }
    Component { id: worktreesMaker; WorktreesFoldout { button: toolbarButton } }
    Component { id: bundleMaker; CommitBundle {} }
    Component { id: branchMaker; BranchDialog {} }
    Component { id: worktreeMaker; WorktreeDialog {} }
    Component { id: joinMaker; JoinDialog {} }
    Component { id: solveMaker; SolveDialog {} }
    Component { id: tagMaker; TagDialog {} }
    Component { id: forkMaker; ForkDialog {} }
    Component { id: lockMaker; LockDialog {} }
    Component { id: checksMaker; ChecksDialog {} }
    Component { id: bringBackMaker; BringBackDialog {} }

    function open(maker, properties) {
        const made = createTemporaryObject(maker, testCase, properties ?? {})
        verify(made)
        made.show(true)
        tryVerify(() => made.opened)
        return made
    }
    function part(popup, name) {
        const found = findChild(popup.contentItem, name) ?? findChild(popup.footer, name)
        verify(found, name)
        return found
    }
    function type(popup, name, text) {
        const field = part(popup, name)
        field.text = text
        field.edited()
    }

    function test_the_keyboard_switches_the_branch() {
        const foldout = open(branchesMaker)
        keyClick(Qt.Key_Down)
        keyClick(Qt.Key_Return)
        compare(CheckedOut.calls, ["load branches", "open refs/heads/bow"])
        tryVerify(() => !foldout.visible)
    }
    function test_typing_filters_the_branches() {
        const foldout = open(branchesMaker)
        keyClick("s")
        compare(part(foldout, "branchList").count, 1)
        keyClick(Qt.Key_Return)
        compare(CheckedOut.calls[1], "open refs/remotes/origin/sail")
    }
    function menuOf(row) {
        const foldout = open(branchesMaker)
        const list = part(foldout, "branchList")
        list.view.forceActiveFocus(Qt.TabFocusReason)
        list.goTo(row, ListPane.Only)
        keyClick(Qt.Key_Menu)
        const find = (name) => findChild(list, name) ?? findChild(testCase.Window.window.contentItem, name)
        tryVerify(() => find("branchBrowser")?.visible)
        return find
    }
    function test_a_branch_is_shown_in_the_browser() {
        const find = menuOf(1)
        Commands.set("view-at-service", { usable: false, reason: "Nobody is signed in at its service" })
        verify(!find("branchBrowser").enabled)
        compare(find("branchBrowser").reason, "Nobody is signed in at its service")
        Commands.set("view-at-service", { usable: true, reason: "" })
        find("branchBrowser").click()
        compare(CheckedOut.calls, ["load branches", "browser refs/heads/bow"])
    }
    function test_a_branch_that_is_only_here_has_no_page_and_no_second_worktree() {
        const find = menuOf(0)
        verify(!find("branchBrowser").enabled && !find("branchWorktree").enabled)
        compare(find("branchBrowser").reason, "The remote does not have this branch")
        compare(find("branchWorktree").reason, "It is checked out here already")
        keyClick(Qt.Key_Escape)
    }
    function test_a_branch_gets_a_worktree() {
        menuOf(1)("branchWorktree").click()
        compare(wanted, ["new-worktree refs/heads/bow"])
        const dialog = open(worktreeMaker, { start: "refs/heads/bow" })
        compare([part(dialog, "worktreeBranch").text, part(dialog, "worktreeFolder").text], ["bow", "/boats/lamp-bow"])
        keyClick(Qt.Key_Return)
        compare(CheckedOut.calls.slice(-2), ["begin worktree refs/heads/bow", "submit |/boats/lamp-bow|false"])
    }
    function test_commits_are_dropped_on_a_branch() {
        const foldout = open(branchesMaker)
        const list = part(foldout, "branchList")
        compare(list.dropKeys, ["commits"])
        const bundle = createTemporaryObject(bundleMaker, testCase, { ids: "aaaaaaaa A longer bow" })
        list.dropped(1, ListPane.On, bundle)
        compare(CheckedOut.calls, ["load branches", "pick refs/heads/bow aaaaaaaa A longer bow"])
        tryVerify(() => !foldout.visible)
    }
    function test_nothing_is_dropped_on_a_pull_request() {
        const foldout = open(branchesMaker)
        part(foldout, "branchTabs").asked(1)
        compare(part(foldout, "branchList").dropKeys.length, 0)
    }
    function test_pull_requests_are_in_their_tab() {
        const foldout = open(branchesMaker)
        part(foldout, "branchTabs").asked(1)
        const list = part(foldout, "branchList")
        compare([list.name, list.count, part(foldout, "branchNew").visible], ["Pull requests", 1, false])
        list.opened(0)
        compare(CheckedOut.calls, ["load branches", "load pulls", "open 7"])
    }
    function test_new_and_merge_are_commands() {
        let foldout = open(branchesMaker)
        part(foldout, "branchNew").click()
        tryVerify(() => !foldout.visible)
        Commands.set("merge", { usable: false, reason: "Nothing to merge" })
        foldout = open(branchesMaker)
        verify(!part(foldout, "branchMerge").enabled)
        compare(Commands.ran, ["new-branch"])
    }
    function test_what_waits_is_reached_from_the_branches() {
        CheckedOut.rebase()
        const foldout = open(branchesMaker)
        verify(part(foldout, "branchWaits").visible && !part(foldout, "branchMerge").visible)
        part(foldout, "branchSolve").click()
        compare(wanted, ["solve-conflicts "])
    }
    function test_a_worktree_opens_and_a_missing_one_goes() {
        let foldout = open(worktreesMaker)
        keyClick(Qt.Key_Down)
        keyClick(Qt.Key_Return)
        tryVerify(() => !foldout.visible)
        foldout = open(worktreesMaker)
        keyClick(Qt.Key_End, Qt.NoModifier)
        part(foldout, "worktreeList").goTo(2, ListPane.Only)
        keyClick(Qt.Key_Return)
        compare(CheckedOut.calls.filter(call => !call.startsWith("load")), ["open /boats/bow", "delete /boats/gone"])
    }
    function test_a_new_branch() {
        const dialog = open(branchMaker, { start: "refs/heads/bow" })
        type(dialog, "branchName", "trunk")
        verify(!part(dialog, "branchDone").enabled)
        type(dialog, "branchName", "longer-bow")
        keyClick(Qt.Key_Return)
        compare(CheckedOut.calls, ["begin branch refs/heads/bow", "submit ||true"])
        tryVerify(() => !dialog.visible)
    }
    function test_another_name_begins_with_the_old_one() {
        const dialog = open(branchMaker, { renames: true, start: "refs/heads/bow" })
        compare([part(dialog, "branchName").text, part(dialog, "branchGoes").visible], ["bow", false])
    }
    function test_the_folder_follows_the_branch_until_it_is_chosen() {
        const dialog = open(worktreeMaker)
        type(dialog, "worktreeBranch", "bow")
        const folder = part(dialog, "worktreeFolder")
        compare(folder.text, "/boats/lamp-bow")
        folder.text = "/elsewhere"
        folder.edited()
        type(dialog, "worktreeBranch", "mast")
        compare(folder.text, "/elsewhere")
        part(dialog, "worktreeDone").click()
        compare(CheckedOut.calls[1], "submit |/elsewhere|false")
    }
    function test_a_merge_says_first_what_it_does() {
        const dialog = open(joinMaker, { start: "refs/heads/bow" })
        tryVerify(() => part(dialog, "joinDone").enabled)
        compare(part(dialog, "joinPreview").text, "3 commits, no conflicts.")
        part(dialog, "joinList").goTo(0, ListPane.Only)
        tryVerify(() => !part(dialog, "joinDone").enabled)
        part(dialog, "joinList").goTo(1, ListPane.Only)
        tryVerify(() => part(dialog, "joinDone").enabled)
        keyClick(Qt.Key_Return)
        compare(CheckedOut.calls.pop(), "go")
    }
    function test_a_conflict_is_solved_by_a_side_and_it_goes_on() {
        CheckedOut.rebase()
        const dialog = open(solveMaker, { start: "It stopped." })
        compare([dialog.title, part(dialog, "solveWhy").text], ["Rebasing bow", "It stopped."])
        part(dialog, "solveTheirs").click()
        part(dialog, "solveList").goTo(1, ListPane.Only)
        part(dialog, "solveOurs").click()
        part(dialog, "solveGiveUp").click()
        verify(dialog.visible, "it asks first")
        CheckedOut.stuck = "1 file still has a conflict"
        verify(!part(dialog, "solveGoOn").enabled)
        compare(part(dialog, "solveGoOn").reason, "1 file still has a conflict")
        CheckedOut.stuck = ""
        part(dialog, "solveGoOn").click()
        compare(CheckedOut.calls, ["load conflicts", "theirs hull.txt", "ours keel.png", "give up", "go on"])
    }
    function test_after_a_solved_file_comes_the_next() {
        CheckedOut.rebase()
        const dialog = open(solveMaker)
        const list = part(dialog, "solveList")
        part(dialog, "solveTheirs").click()
        dialog.items.shownChanged()
        wait(0)
        compare(dialog.row.key, "hull.txt", "it is not solved yet")
        dialog.items.setProperty(0, "traits", "staged")
        dialog.items.move(0, 2, 1)
        dialog.items.shownChanged()
        tryVerify(() => dialog.row.key === "keel.png")
        // Nothing was solved: what the user chose stays.
        list.goTo(2, ListPane.Only)
        dialog.items.shownChanged()
        wait(0)
        compare(dialog.row.key, "hull.txt")
    }
    function test_a_staged_file_has_no_side_to_choose() {
        CheckedOut.rebase()
        const dialog = open(solveMaker)
        part(dialog, "solveList").goTo(2, ListPane.Only)
        verify(!part(dialog, "solveOurs").enabled && !part(dialog, "solveTheirs").enabled && part(dialog, "solveEditor").enabled)
    }
    function test_the_dialog_goes_when_nothing_waits() {
        CheckedOut.rebase()
        const dialog = open(solveMaker)
        CheckedOut.waits = false
        CheckedOut.shownChanged()
        tryVerify(() => !dialog.visible)
    }
    function test_what_was_typed_stays_if_it_fails() {
        const dialog = open(branchMaker)
        dialog.form.fails = true
        type(dialog, "branchName", "bow")
        part(dialog, "branchDone").click()
        compare([dialog.visible, part(dialog, "branchName").text], [true, "bow"])
        dialog.form.busy = true
        verify(dialog.locked && !part(dialog, "branchDone").enabled && !part(dialog, "branchCancel").enabled, "no second time meanwhile")
    }
    function test_a_worktree_in_the_making_can_be_stopped() {
        const dialog = open(worktreeMaker)
        dialog.form.busy = true
        verify(part(dialog, "worktreeBusy").visible)
        part(dialog, "worktreeCancel").click()
        compare(CheckedOut.calls.pop(), "stop")
        verify(dialog.visible)
    }
    function test_a_lock_can_have_a_reason() {
        const dialog = open(lockMaker, { start: "/boats/bow" })
        keyClick("x")
        keyClick(Qt.Key_Return)
        compare(CheckedOut.calls, ["begin lock /boats/bow", "submit x||false"])
    }
    function test_checks_are_looked_at_and_run_again() {
        const dialog = open(checksMaker, { start: "refs/heads/bow" })
        keyClick(Qt.Key_Return)
        part(dialog, "checkAgain").click()
        part(dialog, "checkFailedAgain").click()
        part(dialog, "checkList").goTo(1, ListPane.Only)
        verify(!part(dialog, "checkAgain").enabled)
        verify(!part(dialog, "checkPartial").visible)
        dialog.items.partial = true
        verify(part(dialog, "checkPartial").visible)
        compare(CheckedOut.calls, ["load checks refs/heads/bow", "page 1", "again 1", "run failed again"])
    }
    function test_an_operation_is_taken_back_only_by_its_button() {
        const dialog = open(bringBackMaker)
        verify(part(dialog, "backTake").enabled)
        keyClick(Qt.Key_Down)
        verify(!part(dialog, "backTake").enabled, "it is only kept")
        keyClick(Qt.Key_Up)
        part(dialog, "backTake").click()
        compare(CheckedOut.calls, ["load operations", "back 8"])
        tryVerify(() => !dialog.visible)
    }
    function test_what_was_kept_comes_back_beside_what_is_there() {
        const dialog = open(bringBackMaker)
        keyClick(Qt.Key_Down)
        keyClick(Qt.Key_Return)
        compare([CheckedOut.calls[1], dialog.operation], ["load kept 7", "7"])
        const list = part(dialog, "keptList")
        tryVerify(() => list.activeFocus)
        verify(part(dialog, "keptBranch").visible && !part(dialog, "keptSave").visible)
        keyClick(Qt.Key_Down)
        verify(!part(dialog, "keptBranch").visible && part(dialog, "keptSave").visible)
        type(dialog, "keptFolder", "/boats")
        part(dialog, "keptFolder").input.forceActiveFocus()
        keyClick(Qt.Key_Return)
        compare(CheckedOut.calls[2], "save def:bow.txt /boats")
        verify(dialog.visible && part(dialog, "keptSaved").text.includes("/boats/bow.txt"))
        part(dialog, "backAll").click()
        compare(dialog.operation, "")
        tryVerify(() => part(dialog, "operationList").activeFocus)
    }
    function test_saving_a_copy_is_waited_for_or_stopped() {
        const dialog = open(bringBackMaker, { start: "7" })
        keyClick(Qt.Key_Down)
        type(dialog, "keptFolder", "/slow")
        part(dialog, "keptSave").click()
        verify(part(dialog, "keptSaving").visible && !part(dialog, "keptSave").visible && !part(dialog, "backClose").enabled)
        keyClick(Qt.Key_Escape)
        verify(dialog.visible, "what comes of it would be told to nobody")
        tryVerify(() => part(dialog, "keptStop").activeFocus)
        part(dialog, "keptStop").click()
        compare(CheckedOut.calls.slice(-1), ["stop saving"])
        verify(!dialog.locked && part(dialog, "keptSave").visible && part(dialog, "backClose").enabled)
    }
    function test_a_banner_leads_to_what_was_kept_and_a_commit_becomes_a_branch() {
        const dialog = open(bringBackMaker, { start: "7" })
        verify(part(dialog, "keptList").visible && !part(dialog, "operationList").visible)
        part(dialog, "keptBranch").click()
        compare(CheckedOut.calls.slice(-1), ["branch abc"])
        tryVerify(() => !dialog.visible)
    }
    function test_the_checks_of_this_branch_are_in_the_tab_of_pull_requests() {
        const foldout = open(branchesMaker)
        verify(!part(foldout, "branchHereChecks").visible)
        part(foldout, "branchTabs").asked(1)
        part(foldout, "branchHereChecks").click()
        compare(wanted, ["checks "])
    }
    function test_a_tag_and_a_fork() {
        const tag = open(tagMaker, { start: "abc" })
        type(tag, "tagName", "v1")
        part(tag, "tagMessage").text = "The first"
        part(tag, "tagDone").click()
        const fork = open(forkMaker)
        part(fork, "forkOwner").asked(1)
        part(fork, "forkDone").click()
        compare(CheckedOut.calls, ["begin tag abc", "submit The first||false", "begin fork ", "submit harbour||false"])
    }
}
