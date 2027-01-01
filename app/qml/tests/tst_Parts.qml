import QtQuick
import QtQuick.Templates as T
import QtTest
import AsyaForGit

// The banner, notes, progress, settings and the parts of the window.
TestCase {
    id: testCase

    name: "Parts"
    width: 1000
    height: 400
    visible: true
    when: windowShown

    function init() { mouseMove(testCase, width - 1, height - 1) }
    function cleanup() { Session.reset() }

    Component { id: bannerMaker; Banner { width: 900; text: "Merged longer-bow into main."; action: "Undo" } }
    Component { id: noteMaker; Note { width: 400; kind: Note.Warning; text: "2 files in it have changes that are not committed." } }
    Component { id: progressMaker; ProgressBar { name: "Cloning paper-boats"; width: 200 } }
    Component { id: spinnerMaker; Spinner { text: "Waiting for your browser…" } }
    Component { id: announcerMaker; Announcer {} }
    Component { id: rowMaker; SettingRow { width: 500; title: "Worktrees in the toolbar"; note: "Between repository and branch"; Switch { spoken: "Worktrees" } } }
    Component { id: splitMaker; SplitHandle { id: handle; height: 200; name: "Width of the sidebar"; size: 280; minimum: 220; maximum: 600; initial: 280; onAsked: (wanted) => handle.size = wanted } }
    Component {
        id: overListMaker

        Item {
            property alias handle: edge
            readonly property bool pulls: pulled.active
            property bool pulledOnce: false
            onPullsChanged: pulledOnce = true

            width: 600; height: 200
            Item { id: below; width: 300; height: 200; DragHandler { id: pulled; target: null } }
            SplitHandle { id: edge; x: below.width - width / 2; height: 200; name: "Width of the sidebar"; size: 280; minimum: 220; maximum: 600; initial: 280; onAsked: (wanted) => edge.size = wanted }
        }
    }
    Component { id: toolbarMaker; ToolbarButton { caption: "Current branch"; value: "main"; glyph: "branch"; opens: true } }
    Component { id: titleMaker; TitleBar { width: 1000; MenuBar { Menu { title: "&File" } } } }
    Component { id: spyMaker; SignalSpy {} }

    function make(maker, properties) {
        const item = createTemporaryObject(maker, testCase, properties ?? {})
        verify(item)
        return item
    }
    function spyOn(target, name) { return make(spyMaker, { target: target, signalName: name }) }

    function test_a_banner_says_itself_and_offers_the_way_back() {
        const banner = make(bannerMaker)
        const said = spyOn(banner, "said")
        const acted = spyOn(banner, "acted")
        const closed = spyOn(banner, "closed")
        banner.text = "Rebased longer-bow onto main."
        tryVerify(() => said.count > 0)
        compare(said.signalArguments[said.count - 1][0], "Rebased longer-bow onto main.")
        mouseClick(findChild(banner, "bannerAction"))
        mouseClick(findChild(banner, "bannerClose"))
        compare([acted.count, closed.count], [1, 1])
        compare([banner.implicitHeight, banner.Accessible.role], [40, Accessible.AlertMessage])
        banner.action = ""
        verify(!findChild(banner, "bannerAction").visible)
    }
    function test_a_banner_grows_with_long_words() {
        const banner = make(bannerMaker, { width: 300, text: "A name that is long ".repeat(12) })
        verify(banner.implicitHeight > 40)
    }

    function test_a_note_says_what_kind_it_is() {
        const note = make(noteMaker)
        compare(note.Accessible.name, "Warning: 2 files in it have changes that are not committed.")
        note.kind = Note.Problem
        note.title = "Not created"
        verify(note.Accessible.name.startsWith("Error: Not created: "))
        compare(findChild(note, "noteText").textFormat, Text.PlainText)
    }

    function test_progress() {
        const bar = make(progressMaker, { value: 0.25 })
        const fill = findChild(bar, "progressFill")
        compare([fill.width, bar.Accessible.description], [50, "25 percent"])
        bar.value = 7
        compare(fill.width, 200)
        bar.value = -1
        compare(bar.Accessible.description, "Running")
        compare([bar.Accessible.role, bar.Accessible.name], [Accessible.ProgressBar, "Cloning paper-boats"])
    }
    function test_nothing_moves_with_reduced_motion() {
        Session.reduceMotion = true
        const bar = make(progressMaker)
        const spinner = make(spinnerMaker, { y: 50 })
        wait(200)
        compare(findChild(bar, "progressFill").x, 0)
        compare(findChild(spinner, "spinnerCircle").rotation, 0)
    }
    function test_a_spinner_has_words() {
        const spinner = make(spinnerMaker)
        const words = findChild(spinner, "spinnerText")
        compare(words.Accessible.name, "Waiting for your browser…")
        spinner.maximumWidth = 80
        verify(words.truncated)
        spinner.running = false
        verify(!spinner.visible)
    }

    function test_the_announcer() {
        const announcer = make(announcerMaker)
        const said = spyOn(announcer, "said")
        announcer.say("Pushed to origin", false)
        announcer.say("", true)
        compare(said.count, 1)
        compare([said.signalArguments[0][0], said.signalArguments[0][1]], ["Pushed to origin", false])
    }

    function test_a_setting_stacks_where_there_is_no_room() {
        const row = make(rowMaker)
        const words = spyOn(row, "wordsClicked")
        verify(!row.stacked)
        mouseClick(findChild(row, "settingTitle"))
        compare(words.count, 1)
        row.width = 220
        verify(row.stacked)
        verify(row.implicitHeight > 60)
    }

    function test_the_handle_by_keys() {
        const handle = make(splitMaker)
        const said = spyOn(handle, "said")
        handle.forceActiveFocus(Qt.TabFocusReason)
        compare(findChild(handle, "splitLine").width, 2)
        for (const step of [[Qt.Key_Right, 290], [Qt.Key_Left, 280], [Qt.Key_Home, 220], [Qt.Key_Left, 220], [Qt.Key_End, 600], [Qt.Key_Right, 600], [Qt.Key_Return, 280]]) {
            keyClick(step[0])
            compare(handle.size, step[1])
        }
        tryVerify(() => said.count > 0)
        compare([handle.Accessible.role, handle.Accessible.name], [Accessible.Splitter, "Width of the sidebar"])
    }
    function test_the_handle_by_pointer() {
        const handle = make(splitMaker, { x: 300 })
        mouseDrag(handle, 3, 100, 60, 0)
        tryVerify(() => handle.size > 300 && handle.size <= 345, 1000, String(handle.size))
        mouseDoubleClickSequence(handle, 3, 100)
        compare(handle.size, 280)
    }
    // Half of it lies over the pane beside it, whose rows can be pulled too: the history.
    function test_the_handle_over_a_list_data() { return [{ tag: "left half", at: 1 }, { tag: "right half", at: 5 }] }
    function test_the_handle_over_a_list(data) {
        const both = make(overListMaker)
        const handle = both.handle
        mouseDrag(handle, data.at, 100, 60, 0)
        tryVerify(() => handle.size > 300 && handle.size <= 345, 1000, String(handle.size))
        verify(!both.pulledOnce)
    }

    function test_a_part_of_the_toolbar() {
        const button = make(toolbarMaker)
        const clicks = spyOn(button, "clicked")
        compare([findChild(button, "toolbarFirst").text, findChild(button, "toolbarSecond").text], ["Current branch", "main"])
        compare([button.implicitWidth, button.implicitHeight], [230, 52])
        compare([button.Accessible.name, button.Accessible.role], ["Current branch, main", Accessible.ButtonDropDown])
        compare(findChild(button, "toolbarArrow").glyph, "chevron-down")
        button.forceActiveFocus(Qt.TabFocusReason)
        keyClick(Qt.Key_Down)
        mouseClick(button)
        compare(clicks.count, 2)
        button.open = true
        compare(findChild(button, "toolbarArrow").glyph, "chevron-up")
        verify(button.Accessible.expanded)
        verify(Qt.colorEqual(button.background.color, Theme.pane))
    }
    function test_the_button_for_the_remote() {
        const button = make(toolbarMaker, { opens: false, actionFirst: true, caption: "Last fetched 4 minutes ago", value: "Pull origin", behind: 1, ahead: 2 })
        compare(findChild(button, "toolbarFirst").text, "Pull origin")
        compare(button.Accessible.name, "Pull origin")
        compare(button.Accessible.description, "Last fetched 4 minutes ago, 1 commit to pull, 2 commits to push")
        verify(findChild(button, "toolbarBehind").visible && findChild(button, "toolbarAhead").visible)
        verify(!findChild(button, "toolbarProgress").visible)
        button.running = true
        button.progress = 0.5
        verify(findChild(button, "toolbarProgress").visible)
        button.enabled = false
        button.reason = "Finish it or give it up first"
        verify(button.Accessible.description.endsWith("Finish it or give it up first"))
    }

    function test_a_part_that_is_off_tells_the_pointer_why() {
        const button = make(toolbarMaker, { enabled: false, reason: "Finish it or give it up first" })
        mouseMove(button, 20, 20)
        tryVerify(() => findChild(T.Overlay.overlay, "toolTipText")?.visible ?? false, 3000)
        compare(findChild(T.Overlay.overlay, "toolTipText").text, "Finish it or give it up first")
    }

    function test_the_title_bar_data() {
        return [{ tag: "linux", system: "linux", buttons: true, mark: true }, { tag: "windows", system: "windows", buttons: true, mark: true }, { tag: "macos", system: "macos", buttons: false, mark: false }]
    }
    function test_the_title_bar(data) {
        Session.system = data.system
        const bar = make(titleMaker)
        const close = spyOn(bar, "closeRequested")
        compare(findChild(bar, "windowClose").visible, data.buttons)
        compare(findChild(bar, "appMark").visible, data.mark)
        compare(findChild(bar, "windowTitle").text, "Asya for Git")
        if (data.buttons) {
            mouseClick(findChild(bar, "windowClose"))
            compare(close.count, 1)
            compare(findChild(bar, "windowMinimise").Accessible.name, "Minimise")
            compare(findChild(bar, "windowMaximise").text, "Maximise")
        }
        compare(findChild(bar, "windowClose").implicitWidth, data.system === "windows" ? 46 : 28)
        compare(bar.implicitHeight, 44)
    }
}
