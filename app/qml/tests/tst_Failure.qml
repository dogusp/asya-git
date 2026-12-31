import QtQuick
import QtTest
import AsyaForGit

// The dialog for what went wrong, and the window for a start that did.
TestCase {
    id: testCase

    name: "Failure"
    width: 900
    height: 700
    visible: true
    when: windowShown

    function cleanup() {
        Notices.reset()
        Shell.reset()
    }

    Component { id: failureMaker; Item { property alias dialog: one; anchors.fill: parent; FailureDialog { id: one } } }
    Component { id: startMaker; StartProblem {} }

    function make() {
        const item = createTemporaryObject(failureMaker, testCase)
        verify(item)
        return item.dialog
    }
    function part(dialog, name) { return findChild(dialog.contentItem, name) ?? findChild(dialog.footer, name) }

    function test_it_says_what_happened_and_what_can_be_done() {
        const dialog = make()
        verify(!dialog.visible)
        Notices.fail({ title: "The branch was not pushed.", text: "The remote has <b>commits</b> that are not here.", details: "! [rejected]", ways: ["Pull", "Fetch"] })
        tryVerify(() => dialog.opened)
        compare([dialog.title, part(dialog, "failureText").text], ["The branch was not pushed.", "The remote has <b>commits</b> that are not here."])
        compare(part(dialog, "failureText").textFormat, Text.PlainText)
        // The best is the last, and Enter does it.
        const best = part(dialog, "failureWay0")
        tryVerify(() => best.mapToItem(null, 0, 0).x > part(dialog, "failureWay1").mapToItem(null, 0, 0).x)
        compare(dialog.defaultButton, best)
        keyClick(Qt.Key_Return)
        compare(Notices.calls, ["way 0"])
        verify(!dialog.visible)
    }
    function test_details_can_be_seen_and_copied() {
        const dialog = make()
        Notices.fail({ title: "It failed.", text: "Something went wrong.", details: "fatal: odd" })
        tryVerify(() => dialog.opened)
        verify(!part(dialog, "failureDetails").visible)
        tryVerify(() => part(dialog, "failureMore").y > 0)
        mouseClick(part(dialog, "failureMore"))
        verify(part(dialog, "failureDetails").visible)
        compare(part(dialog, "failureDetails").text, "fatal: odd")
        tryVerify(() => part(dialog, "failureCopy").y > part(dialog, "failureDetails").y)
        mouseClick(part(dialog, "failureCopy"))
        compare(Shell.copied, "fatal: odd")
    }
    function test_the_next_one_comes_after_it() {
        const dialog = make()
        Notices.waiting = [{ title: "Second.", text: "b" }]
        Notices.fail({ title: "First.", text: "a" })
        tryVerify(() => dialog.opened)
        verify(!part(dialog, "failureMore").visible)
        compare(dialog.defaultButton, part(dialog, "failureClose"))
        keyClick(Qt.Key_Escape)
        tryVerify(() => dialog.opened && dialog.title === "Second.")
        keyClick(Qt.Key_Escape)
        compare(Notices.calls, ["way -1", "way -1"])
        verify(!dialog.visible)
    }
    function test_a_start_that_failed_has_a_window() {
        Shell.problem = "Asya for Git could not start, because the disk is full."
        const window = createTemporaryObject(startMaker, null)
        tryVerify(() => window.visible)
        compare(findChild(window.contentItem, "startProblem").text, Shell.problem)
        mouseClick(findChild(window.contentItem, "startClose"))
        tryVerify(() => !window.visible)
    }
}
