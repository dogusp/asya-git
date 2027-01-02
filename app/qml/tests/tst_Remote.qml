pragma ComponentBehavior: Bound

import QtQuick
import QtTest
import AsyaForGit

// The button for the remote with its other choices, and the dialog for what has to be decided.
TestCase {
    id: testCase

    name: "Remote"
    width: 1280
    height: 700
    visible: true
    when: windowShown

    function cleanup() {
        Questions.reset()
        RemoteButton.reset()
        Repository.reset()
        Commands.reset()
    }

    Component { id: toolbarMaker; Toolbar { width: testCase.width } }
    Component { id: questionMaker; Item { property alias dialog: one; anchors.fill: parent; QuestionDialog { id: one } } }

    function make(maker) {
        const item = createTemporaryObject(maker, testCase)
        verify(item)
        return item
    }
    function part(dialog, name) { return findChild(dialog.contentItem, name) ?? findChild(dialog.footer, name) }

    function test_the_button_says_and_does_what_rust_says() {
        const bar = make(toolbarMaker)
        verify(!bar.sync.enabled)
        RemoteButton.action = "Push origin"
        RemoteButton.below = "Last fetched 4 minutes ago"
        RemoteButton.ahead = 3
        RemoteButton.usable = true
        compare([bar.sync.value, bar.sync.caption, bar.sync.ahead], ["Push origin", "Last fetched 4 minutes ago", 3])
        mouseClick(bar.sync)
        compare(RemoteButton.calls, ["press"])
        bar.sync.forceActiveFocus(Qt.TabFocusReason)
        keyClick(Qt.Key_Return)
        compare(RemoteButton.calls, ["press", "press"])
    }
    function test_new_tags_are_offered_like_commits() {
        const bar = make(toolbarMaker)
        verify(!bar.sync.strong)
        RemoteButton.kind = "push-tags"
        RemoteButton.action = "Push origin"
        RemoteButton.below = "1 tag is only here"
        RemoteButton.usable = true
        verify(bar.sync.strong)
        compare(bar.sync.caption, "1 tag is only here")
    }

    // --- Commits over the button of the branches ---

    Component { id: bundleMaker; CommitBundle { onTaken: ids = "aaaaaaaa A longer bow" } }
    property string wanted
    Connections {
        target: Repository

        function onWanted(dialog, text) { testCase.wanted = dialog + " " + text }
    }
    function hold(bar) {
        const bundle = createTemporaryObject(bundleMaker, testCase)
        const over = bar.branch.mapToItem(testCase, bar.branch.width / 2, bar.branch.height / 2)
        bundle.follow(Qt.point(over.x - 2, over.y))
        bundle.follow(over)
        tryVerify(() => findChild(bar, "branchDrop").containsDrag)
        return bundle
    }
    function test_commits_held_over_the_branch_open_the_list() {
        const bar = make(toolbarMaker)
        const bundle = hold(bar)
        tryVerify(() => Commands.ran.length === 1)
        compare(Commands.ran, ["branches"])
        bar.opened = bar.branch
        let away = 0
        bar.putAway.connect(() => ++away)
        bundle.follow(Qt.point(testCase.width / 2, testCase.height - 20))
        bundle.end()
        compare([away, Commands.ran.length], [1, 1], "nobody took them, so the list goes again")
    }
    function test_commits_dropped_on_the_branch_ask_for_which() {
        wanted = ""
        const bundle = hold(make(toolbarMaker))
        bundle.end()
        compare([wanted, Commands.ran.length], ["cherry-pick aaaaaaaa A longer bow", 0])
    }

    function test_what_runs_can_be_stopped() {
        Repository.shown = true
        RemoteButton.running = true
        RemoteButton.canForce = true
        const bar = make(toolbarMaker)
        const more = findChild(bar, "toolbarSyncMore")
        more.forceActiveFocus(Qt.TabFocusReason)
        keyClick(Qt.Key_Space)
        tryVerify(() => more.active)
        keyClick(Qt.Key_Return)
        compare(RemoteButton.calls, ["stop"])
    }
    function test_the_other_choices_stay_in_the_toolbar() {
        Repository.shown = true
        const bar = make(toolbarMaker)
        const more = findChild(bar, "toolbarSyncMore")
        verify(more.visible)
        verify(more.mapToItem(bar, more.width, 0).x <= bar.width)
    }

    function test_a_question_is_answered_by_its_number() {
        const dialog = make(questionMaker).dialog
        verify(!dialog.visible)
        Questions.ask({ title: "Merge or rebase?", text: "You have <b>1 commit</b>.", ways: ["Merge", "Rebase"] })
        tryVerify(() => dialog.opened)
        compare([dialog.title, part(dialog, "questionText").text], ["Merge or rebase?", "You have <b>1 commit</b>."])
        compare(part(dialog, "questionText").textFormat, Text.PlainText)
        verify(!part(dialog, "questionNever").visible)
        keyClick(Qt.Key_Return)
        compare(Questions.calls, ["answer 1 0 false"])
        verify(!dialog.visible)
    }
    function test_enter_never_deletes() {
        const dialog = make(questionMaker).dialog
        Questions.ask({ title: "Discard 1 file?", lines: ["bow.rs"], ways: ["Discard"], deletes: true, canStopAsking: true })
        tryVerify(() => dialog.opened)
        const leave = part(dialog, "questionLeave")
        tryVerify(() => leave.activeFocus)
        keyClick(Qt.Key_Return)
        compare(Questions.calls, ["answer 1 -1 false"])
    }
    function test_every_way_that_deletes_looks_like_it() {
        const dialog = make(questionMaker).dialog
        Questions.ask({ title: "Delete bow?", ways: ["Delete", "Delete at origin too"], deletes: true, deleting: 3 })
        tryVerify(() => dialog.opened)
        compare([part(dialog, "questionWay0").kind, part(dialog, "questionWay1").kind], [Button.Danger, Button.Danger])
    }
    function test_it_can_be_told_not_to_ask_again() {
        const dialog = make(questionMaker).dialog
        Questions.ask({ title: "Discard 1 file?", ways: ["Discard"], deletes: true, canStopAsking: true })
        tryVerify(() => dialog.opened)
        const never = part(dialog, "questionNever")
        never.click()
        part(dialog, "questionWay0").click()
        compare(Questions.calls, ["answer 1 0 true"])
    }
    function test_the_next_question_comes_after_the_first() {
        const dialog = make(questionMaker).dialog
        Questions.ask({ title: "One?", ways: ["Yes"] })
        Questions.waiting = [{ title: "Two?", ways: ["Yes"] }]
        tryVerify(() => dialog.opened)
        keyClick(Qt.Key_Escape)
        tryVerify(() => dialog.opened && dialog.title === "Two?")
        compare(Questions.calls, ["answer 1 -1 false"])
    }
    function test_a_question_that_makes_no_sense_any_more_goes() {
        const dialog = make(questionMaker).dialog
        Questions.ask({ title: "One?", ways: ["Yes"] })
        tryVerify(() => dialog.opened)
        Questions.ask(undefined)
        tryVerify(() => !dialog.visible)
        compare(Questions.calls, ["answer 1 -1 false"])
    }
}
