import QtQuick
import QtTest
import AsyaForGit

// The window: title bar, menus, toolbar, the places for screens, foldouts and dialogs, and how the keyboard goes through them.
TestCase {
    id: testCase

    name: "Window"
    width: 1200
    height: 760
    visible: true
    when: windowShown

    function init() {
        mouseMove(testCase, width - 1, height - 1)
    }
    function cleanup() {
        Session.reset()
        WindowFrame.reset()
        Commands.reset()
        Notices.reset()
        Repository.reset()
        Shell.reset()
        CheckedOut.reset()
    }

    Component {
        id: foldoutMaker

        Foldout {
            id: foldout

            name: "Branches"
            initialFocusItem: filter

            TextField { id: filter; objectName: "filter"; name: "Filter"; width: 200 }
        }
    }
    Component {
        id: dialogMaker

        Dialog {
            title: "New branch"

            TextField { objectName: "branchName"; label: "Name"; width: 200 }
        }
    }
    Component {
        id: bodyMaker

        WindowBody {
            width: testCase.width
            height: testCase.height
            foldouts: ({ "branches": foldoutMaker, "repositories": foldoutMaker, "worktrees": foldoutMaker })
            dialogs: ({ "new-branch": dialogMaker })
            sidebar: Component {
                FocusScope {
                    Button { objectName: "first"; text: "First" }
                    Button { objectName: "second"; text: "Second"; y: 40 }
                }
            }
            content: Component {
                FocusScope { TextField { objectName: "summary"; label: "Summary"; width: 200 } }
            }
        }
    }
    Component { id: placeMaker; DialogPlace { width: 800; height: 600 } }
    Component { id: plainMaker; Dialog { title: "Settings" } }
    Component { id: boundMaker; Dialog { title: "Merge"; ofRepository: true } }
    Component { id: bareMaker; WindowBody { width: testCase.width; height: testCase.height } }
    Component { id: bandMaker; ResizeBand { width: 400; height: 300 } }
    Component { id: barMaker; TitleBar { width: 1000 } }
    Component { id: spyMaker; SignalSpy {} }

    function make(maker, properties) {
        const item = createTemporaryObject(maker, testCase, properties ?? {})
        verify(item)
        return item
    }
    function spyOn(target, name) { return make(spyMaker, { target: target, signalName: name }) }
    function focused() { return testCase.Window.activeFocusItem }
    function isIn(item, around) {
        for (let at = item; at; at = at.parent) {
            if (at === around)
                return true
        }
        return false
    }

    // --- Dialogs ---

    function test_dialogs_of_a_repository_go_with_it() {
        for (const change of [() => { Repository.key = "2" }, () => { Repository.folder = "/boats/lamp-bow" }]) {
            Repository.key = "1"
            Repository.folder = "/boats/lamp"
            const place = make(placeMaker)
            const plain = place.open(plainMaker, {}, false)
            const bound = place.open(boundMaker, {}, false)
            compare(place.current, bound)
            change()
            tryVerify(() => place.all.length === 1)
            compare(place.current, plain, "one that is about nothing of it stays")
            plain.close()
        }
        Repository.reset()
    }

    // --- Dropping folders ---

    // As much of Qt's DragEvent as is used. QtTest can't drag anything into a window.
    function dragOf(list, actions) {
        return {
            supportedActions: actions ?? Qt.CopyAction | Qt.MoveAction | Qt.LinkAction,
            accepted: true,
            chosen: Qt.IgnoreAction,
            getDataAsString(format) { return format === "text/uri-list" ? list : "" },
            accept(action) { this.accepted = true; this.chosen = action }
        }
    }

    function test_a_folder_that_hangs_over_the_window_is_taken_when_it_is_dropped() {
        const body = make(bodyMaker)
        const area = findChild(body, "folderDrop")
        const hint = findChild(body, "dropHint")
        const said = spyOn(findChild(body, "announcer"), "said")
        compare(area.keys.join(), "text/uri-list")
        verify(area.enabled && !hint.visible)
        const drag = dragOf("file:///boats/lamp\r\n")
        area.look(drag)
        verify(drag.accepted && hint.visible)
        compare(drag.chosen, Qt.CopyAction, "a move would delete it where it comes from")
        compare(findChild(body, "dropTitle").text, "Drop to open the repository")
        compare(said.count, 1)
        verify(said.signalArguments[0][0].startsWith("Drop to open the repository"))
        // Some systems give the list only once.
        const drop = dragOf("")
        area.take(drop)
        verify(drop.accepted && !hint.visible)
        compare(Shell.dropped, ["file:///boats/lamp\r\n"])
        area.take(dragOf("file:///boats/lamp"))
        compare(Shell.dropped.length, 1, "nothing hung there")
    }
    function test_several_are_dropped_together() {
        const body = make(bodyMaker)
        const area = findChild(body, "folderDrop")
        const drag = dragOf("file:///boats/lamp\r\nfile:///boats/oar\r\n", Qt.LinkAction)
        area.look(drag)
        compare(drag.chosen, Qt.LinkAction)
        compare(findChild(body, "dropTitle").text, "Drop to add these to your repositories")
        area.exited()
        verify(!findChild(body, "dropHint").visible)
        compare(Shell.dropped, [])
    }
    function test_a_folder_of_another_computer_is_answered_with_words() {
        const body = make(bodyMaker)
        const area = findChild(body, "folderDrop")
        const drag = dragOf("file://nas/boats/lamp\r\n")
        area.look(drag)
        verify(drag.accepted && findChild(body, "dropHint").visible)
        compare(findChild(body, "dropTitle").text, "This is on another computer")
        compare(findChild(body, "dropText").text, "Choose it with File, Add local repository.")
        area.take(dragOf(""))
        compare(Shell.dropped, ["file://nas/boats/lamp\r\n"], "the line under the toolbar says it again")
        verify(!area.elsewhere && !findChild(body, "dropHint").visible)
    }
    function test_nothing_else_is_taken_data() {
        return [
            { tag: "an address", list: "https://example.org/lamp.git\r\n", actions: Qt.CopyAction },
            { tag: "nothing", list: "", actions: Qt.CopyAction },
            { tag: "only to move", list: "file:///boats/lamp", actions: Qt.MoveAction }
        ]
    }
    function test_nothing_else_is_taken(row) {
        const body = make(bodyMaker)
        const area = findChild(body, "folderDrop")
        const drag = dragOf(row.list, row.actions)
        area.look(drag)
        verify(!drag.accepted && !findChild(body, "dropHint").visible)
        area.take(dragOf(row.list, row.actions))
        compare(Shell.dropped, [])
    }
    function test_a_foldout_makes_room_and_a_dialog_does_not() {
        const body = make(bodyMaker)
        const area = findChild(body, "folderDrop")
        body.run("branches")
        verify(body.foldoutPlace.current)
        area.look(dragOf("file:///boats/lamp"))
        tryVerify(() => !body.foldoutPlace.current)
        verify(findChild(body, "dropHint").visible)
        body.run("new-branch")
        verify(!area.enabled && !findChild(body, "dropHint").visible)
        body.dialogPlace.current.close()
        tryVerify(() => area.enabled)
        Notices.fail({ title: "The branch was not pushed.", text: "The server can't be reached." })
        tryVerify(() => !area.enabled)
    }

    // --- Title bar ---

    // QtTest leaves half a second between two releases, so that no two taps become a double one. The second one is said here.
    function doubleTap(item, left, top, handler) {
        const taps = findChild(item, handler)
        let point = null
        const keep = (at) => point = at
        taps.tapped.connect(keep)
        mouseClick(item, left, top)
        taps.tapped.disconnect(keep)
        taps.doubleTapped(point, Qt.LeftButton)
    }

    function test_the_buttons_stand_where_the_desktop_has_them() {
        WindowFrame.buttonsLeft = ["close"]
        WindowFrame.buttonsRight = ["maximise"]
        const bar = make(barMaker)
        const close = findChild(bar, "windowClose")
        const maximise = findChild(bar, "windowMaximise")
        verify(close.mapToItem(bar, 0, 0).x < 100 && maximise.mapToItem(bar, 0, 0).x > 900)
        verify(!findChild(bar, "windowMinimise"))
        verify(findChild(bar, "appMark").mapToItem(bar, 0, 0).x > close.width, "our mark makes room")
        WindowFrame.buttonsLeft = []
        WindowFrame.buttonsRight = []
        verify(!findChild(bar, "windowClose"), "a tiling desktop has none")
    }
    function test_a_right_click_opens_the_desktops_menu() {
        const bar = make(barMaker)
        mouseClick(bar, 600, 20, Qt.RightButton)
        compare(WindowFrame.calls, ["menu 600 20"])
    }
    function test_a_double_click_does_what_the_desktop_says() {
        const bar = make(barMaker)
        WindowFrame.doubleClickDoes = "menu"
        waitForPolish(testCase.Window.window)
        doubleTap(bar, 600, 20, "titleTaps")
        compare(WindowFrame.calls, ["menu 600 20"])
        WindowFrame.doubleClickDoes = "nothing"
        doubleTap(bar, 600, 20, "titleTaps")
        compare(WindowFrame.calls.length, 1)
    }
    function test_windows_has_the_pointer_over_the_maximise_button() {
        Session.system = "windows"
        const button = findChild(make(barMaker), "windowMaximise")
        verify(!button.lit && !button.held)
        WindowFrame.maximiseOver = true
        verify(button.lit)
        WindowFrame.maximiseDown = true
        verify(button.held)
    }
    function test_a_mac_says_how_much_room_its_buttons_need() {
        Session.system = "macos"
        const bar = make(barMaker)
        const title = findChild(bar, "windowTitle")
        verify(!findChild(bar, "windowClose").visible)
        compare(title.from, 78 + Theme.space12)
        WindowFrame.macRoom = 90
        compare(title.from, 90 + Theme.space8 + Theme.space12)
        WindowFrame.macRoom = 0
        compare(title.from, Theme.space16 + Theme.space12, "none in full screen")
    }

    // --- Resizing ---

    function test_every_edge_and_corner_can_be_taken_hold_of() {
        const band = make(bandMaker)
        const at = (x, y) => {
            const grip = band.childAt(x, y)
            return grip?.objectName === "resizeGrip" ? grip.edges : 0
        }
        compare([at(200, 1), at(200, 299), at(1, 150), at(399, 150)], [Qt.TopEdge, Qt.BottomEdge, Qt.LeftEdge, Qt.RightEdge])
        compare([at(1, 1), at(10, 1), at(1, 10)], Array(3).fill(Qt.TopEdge | Qt.LeftEdge))
        compare([at(399, 299), at(390, 299), at(399, 290)], Array(3).fill(Qt.BottomEdge | Qt.RightEdge))
        compare([at(399, 1), at(1, 299)], [Qt.TopEdge | Qt.RightEdge, Qt.BottomEdge | Qt.LeftEdge])
        compare(at(200, 150), 0)
    }

    // --- Commands ---

    function test_a_menu_entry_is_the_command() {
        const body = make(bodyMaker)
        const entry = () => findEntry(findChild(body, "mainMenu"), "new-branch")
        compare([entry().text, entry().enabled], ["new-branch", true])
        Commands.set("new-branch", { usable: false, reason: "Open a repository first", subject: "<b>a</b> & b" })
        compare([entry().enabled, entry().reason, entry().subject], [false, "Open a repository first", "<b>a</b> & b"])
        compare(entry().action, null)
        entry().triggered()
        compare(Commands.ran, ["new-branch"], "and only that")
    }
    function test_a_mac_gets_actions_for_its_own_menu_bar() {
        Session.system = "macos"
        const body = make(bodyMaker)
        const entry = findEntry(findChild(body, "mainMenu"), "new-repository")
        Commands.set("new-repository", { subject: "a & b" })
        compare([entry.action.text, entry.action.shortcut], ["new-repository a && b", "Ctrl+N"])
        entry.action.trigger()
        compare(Commands.ran, ["new-repository"], "once, not by the entry as well")
    }
    function test_only_a_mac_offers_the_command_for_the_terminal() {
        for (const [system, offered] of [["linux", false], ["windows", false], ["macos", true]]) {
            Session.system = system
            const body = make(bodyMaker)
            const bar = findChild(body, "mainMenu")
            bar.menuAt(0).open()
            tryCompare(bar.menuAt(0), "opened", true)
            // Of what is in a closed menu nothing is visible.
            verify(findEntry(bar, "settings").visible, system)
            compare(findEntry(bar, "terminal-command").visible, offered, system)
            bar.menuAt(0).close()
            body.destroy()
        }
    }
    function findEntry(bar, command) {
        for (let menu = 0; menu < bar.count; ++menu) {
            for (let index = 0; index < bar.menuAt(menu).count; ++index) {
                const item = bar.menuAt(menu).itemAt(index)
                if (item.command === command)
                    return item
            }
        }
        return null
    }
    function test_keys_do_commands() {
        make(bodyMaker).forceActiveFocus()
        keyClick(Qt.Key_N, Qt.ControlModifier)
        keyClick(Qt.Key_Equal, Qt.ControlModifier)
        keyClick(Qt.Key_P, Qt.ControlModifier)
        compare(Commands.ran, ["new-repository", "text-larger"], "what makes no sense does nothing")
    }
    function test_in_a_field_the_keys_that_take_words_away_do_only_that() {
        const body = make(bodyMaker)
        const field = findChild(body, "summary")
        field.forceActiveFocus()
        field.text = "Longer bow"
        field.input.cursorPosition = field.text.length
        keyClick(Qt.Key_Backspace, Qt.ControlModifier)
        keyClick(Qt.Key_Backspace, Qt.ControlModifier | Qt.ShiftModifier)
        compare(Commands.ran, [])
        verify(field.text.length < "Longer bow".length)
        findChild(body, "first").forceActiveFocus()
        keyClick(Qt.Key_Backspace, Qt.ControlModifier)
        compare(Commands.ran, ["remove-repository"])
    }
    function test_a_mac_has_the_second_keys_beside_its_menu_bar() {
        Session.system = "macos"
        const keys = findChild(make(bareMaker), "commandShortcuts")
        const found = []
        for (let index = 0; index < keys.list.count; ++index) {
            const shortcut = keys.list.objectAt(index)
            if (shortcut.enabled)
                found.push(shortcut.command + " " + shortcut.sequences.join(" "))
        }
        compare(found, ["text-larger Ctrl+="], "the menu bar has all others")
    }

    // --- Closing ---

    function test_the_window_waits_for_what_writes() {
        const body = make(bodyMaker)
        const dialog = findDialog(body, "closeDialog")
        const close = spyOn(body, "closeRequested")
        Shell.running = ["Pushing <b>longer-bow</b> to origin", "Committing"]
        body.askBeforeClosing()
        tryVerify(() => dialog.opened)
        const line = findChild(dialog.contentItem, "stillRunning")
        compare([line.text, line.textFormat], ["Pushing <b>longer-bow</b> to origin", Text.PlainText])
        Shell.running = ["Committing"]
        verify(dialog.visible && close.count === 0)
        Shell.running = []
        verify(!dialog.visible)
        compare(close.count, 1)
    }
    function test_it_can_be_stopped_or_stay_open() {
        const body = make(bodyMaker)
        const dialog = findDialog(body, "closeDialog")
        const close = spyOn(body, "closeRequested")
        Shell.running = ["Rebasing"]
        body.askBeforeClosing()
        tryVerify(() => dialog.opened)
        // Enter and Esc stop nothing.
        keyClick(Qt.Key_Return)
        verify(!dialog.visible && !Shell.stopped)
        body.askBeforeClosing()
        tryVerify(() => dialog.opened)
        findChild(dialog.footer, "closeStop").click()
        verify(Shell.stopped && dialog.visible && close.count === 0, "it is waited for")
        Shell.running = []
        compare(close.count, 1)
        // One that was kept open does not close later.
        Shell.running = ["Rebasing"]
        body.askBeforeClosing()
        tryVerify(() => dialog.opened)
        verify(!dialog.stopping)
        keyClick(Qt.Key_Escape)
        Shell.running = []
        compare(close.count, 1)
    }
    function test_an_error_keeps_the_window() {
        const body = make(bodyMaker)
        const close = spyOn(body, "closeRequested")
        Shell.running = ["Pushing"]
        body.askBeforeClosing()
        Notices.fail({ title: "The branch was not pushed.", text: "No connection." })
        Shell.running = []
        compare(close.count, 0)
        verify(!findDialog(body, "closeDialog").visible)
        verify(findDialog(body, "failureDialog").visible)
    }
    // A popup is no child of an item in the way findChild looks.
    function findDialog(body, name) {
        for (const one of body.data) {
            if (one.objectName === name)
                return one
        }
        fail(name + " is not there")
        return null
    }

    function test_alt_alone_goes_to_the_menus() {
        const body = make(bodyMaker)
        const field = findChild(body, "summary")
        field.forceActiveFocus()
        const before = focused()
        keyPress(Qt.Key_Alt, Qt.AltModifier)
        keyRelease(Qt.Key_Alt)
        compare(findChild(body, "mainMenu").focusedIndex, 0)
        keyPress(Qt.Key_Alt, Qt.AltModifier)
        keyRelease(Qt.Key_Alt)
        compare(focused(), before)
    }
    function test_what_nothing_here_knows_is_handed_on() {
        const body = make(bareMaker)
        const asked = spyOn(body, "commandAsked")
        Commands.asked("find")
        compare(asked.signalArguments[0][0], "find")
    }
    function test_the_end_is_asked_for() {
        const body = make(bareMaker)
        const close = spyOn(body, "closeRequested")
        Shell.quitAsked()
        mouseClick(findChild(body, "windowClose"))
        compare(close.count, 2)
    }

    // --- Edit menu ---

    function test_the_edit_menu_is_about_the_field_that_had_the_keyboard() {
        const body = make(bodyMaker)
        const summary = findChild(body, "summary")
        summary.forceActiveFocus()
        summary.text = "Longer bow"
        tryVerify(() => Commands.editor.startsWith("field") && Commands.editor.endsWith("text"))
        Commands.asked("select-all")
        tryVerify(() => Commands.editor.includes("selection"))
        keyClick(Qt.Key_F10)
        verify(findChild(body, "mainMenu").focusedIndex >= 0)
        wait(0)
        verify(Commands.editor.includes("selection"), "the menus have the keyboard, and it is still about the field")
        Commands.asked("cut")
        compare(summary.text, "")
        keyClick(Qt.Key_F10)
        findChild(body, "first").forceActiveFocus()
        tryCompare(Commands, "editor", "")
        Commands.asked("paste")
    }

    // --- Toolbar and foldouts ---

    function test_a_button_of_the_toolbar_does_its_command() {
        const body = make(bodyMaker)
        waitForPolish(testCase.Window.window)
        mouseClick(body.toolbar.branch)
        compare(Commands.ran, ["branches"])
        Commands.set("worktrees", { usable: false, reason: "Open a repository first" })
        verify(!body.toolbar.worktree.enabled)
        compare(body.toolbar.worktree.reason, "Open a repository first")
    }
    function test_one_click_goes_from_one_foldout_to_the_next() {
        const body = make(bodyMaker)
        Commands.asked("branches")
        verify(body.foldoutPlace.current.visible && body.toolbar.branch.open)
        tryVerify(() => isIn(focused(), findChild(body.foldoutPlace.current.contentItem, "filter")))
        Commands.asked("repositories")
        verify(body.toolbar.repository.open && !body.toolbar.branch.open)
        Commands.asked("repositories")
        compare(body.foldoutPlace.current, null)
        verify(!body.toolbar.repository.open)
    }
    function test_escape_gives_the_keyboard_back_to_where_it_was() {
        const body = make(bodyMaker)
        const second = findChild(body, "second")
        second.forceActiveFocus(Qt.TabFocusReason)
        Commands.asked("branches")
        tryVerify(() => body.foldoutPlace.current?.opened)
        keyClick(Qt.Key_Escape)
        tryCompare(body.foldoutPlace, "current", null)
        tryVerify(() => focused() === second)
    }
    function test_a_setting_hides_the_worktrees_but_not_their_keys() {
        WindowFrame.worktreesShown = false
        const body = make(bodyMaker)
        verify(!body.toolbar.worktree.visible)
        waitForPolish(testCase.Window.window)
        compare(body.toolbar.branch.x, body.toolbar.repository.width)
        Commands.asked("worktrees")
        verify(body.toolbar.repository.open)
    }
    function test_the_parts_of_the_toolbar_share_a_narrow_window() {
        WindowFrame.sidebarWidth = 600
        WindowFrame.worktreeWidth = 480
        WindowFrame.branchWidth = 480
        const body = make(bodyMaker, { width: 960 })
        const sync = body.toolbar.sync
        verify(sync.mapToItem(body, sync.width, 0).x <= 960)
        compare(findChild(body, "sidebarPlace").width, body.toolbar.repository.width)
        verify(body.toolbar.branch.width >= 180)
    }
    function test_the_repository_is_as_wide_as_the_sidebar_and_the_others_stay() {
        const body = make(bodyMaker)
        const widths = () => [body.toolbar.repository.width, findChild(body, "sidebarPlace").width, body.toolbar.worktree.width, body.toolbar.branch.width]
        compare(widths(), [280, 280, 230, 230])
        WindowFrame.sidebarWidth = 400
        compare(widths(), [400, 400, 230, 230])
        findChild(body, "repositoryEdge").forceActiveFocus(Qt.TabFocusReason)
        keyClick(Qt.Key_Right)
        compare(WindowFrame.calls[WindowFrame.calls.length - 1], "pane sidebar 410", "both lines are one")
    }
    function test_the_lines_change_what_is_beside_them() {
        const body = make(bodyMaker)
        const edge = findChild(body, "sidebarEdge")
        edge.forceActiveFocus(Qt.TabFocusReason)
        keyClick(Qt.Key_Right)
        compare(WindowFrame.calls[WindowFrame.calls.length - 1], "pane sidebar 290")
        findChild(body, "branchEdge").forceActiveFocus(Qt.TabFocusReason)
        keyClick(Qt.Key_Home)
        compare(WindowFrame.calls[WindowFrame.calls.length - 1], "pane branch 180")
    }
    function test_an_empty_window_has_no_sidebar() {
        const body = make(bareMaker)
        verify(!body.sidebarShown && !findChild(body, "sidebarEdge").visible)
        make(bodyMaker)
        verify(WindowFrame.calls.includes("sidebar true"))
    }
    function test_without_a_repository_there_is_no_toolbar() {
        const body = make(bodyMaker, { toolbarShown: false })
        compare([body.toolbar.visible, body.toolbar.height], [false, 0])
    }

    // --- Dialogs ---

    function test_a_command_opens_its_dialog() {
        const body = make(bodyMaker)
        const first = findChild(body, "first")
        first.forceActiveFocus(Qt.TabFocusReason)
        Commands.asked("new-branch")
        const dialog = body.dialogPlace.current
        tryVerify(() => dialog.opened)
        keyClick(Qt.Key_Escape)
        compare(body.dialogPlace.current, null)
        tryVerify(() => focused() === first)
    }

    // --- Going round ---

    function test_f6_goes_from_part_to_part() {
        const body = make(bodyMaker)
        const places = ["toolbar", "sidebarPlace", "contentPlace"].map(name => findChild(body, name))
        const second = findChild(body, "second")
        second.forceActiveFocus(Qt.TabFocusReason)
        keyClick(Qt.Key_F6)
        verify(isIn(focused(), places[2]))
        keyClick(Qt.Key_F6)
        verify(isIn(focused(), places[0]), "the banner is not there")
        keyClick(Qt.Key_F6)
        compare(focused(), second, "where the keyboard was in it")
        keyClick(Qt.Key_F6, Qt.ShiftModifier)
        verify(isIn(focused(), places[0]))
        verify(focused().visualFocus)
    }
    function test_f6_stays_with_an_open_foldout() {
        const body = make(bodyMaker)
        Commands.asked("branches")
        tryVerify(() => isIn(focused(), body.foldoutPlace.part))
        keyClick(Qt.Key_F6)
        verify(isIn(focused(), body.toolbar))
        keyClick(Qt.Key_F6)
        verify(isIn(focused(), body.foldoutPlace.part))
    }

    // --- Commits that are pulled from the history ---

    Component { id: branchesMaker; BranchesFoldout {} }
    Component {
        id: historyMaker

        WindowBody {
            width: testCase.width
            height: testCase.height
            foldouts: ({ "branches": branchesMaker })
            sidebar: Component { HistoryPane {} }
        }
    }
    function moveOver(item, x, y) {
        waitForPolish(testCase.Window.window)
        const at = item.mapToItem(testCase, x, y)
        mouseMove(testCase, at.x - 2, at.y)
        mouseMove(testCase, at.x, at.y)
    }
    function release(item, x, y) {
        const at = item.mapToItem(testCase, x, y)
        mouseRelease(testCase, at.x, at.y)
        const bundle = findChild(testCase.Window.contentItem, "pulledCommits")
        tryVerify(() => !bundle?.held)
        wait(0)
    }
    // The third commit, held by the mouse.
    function pullCommit(body) {
        const history = findChild(body, "commitList")
        tryVerify(() => history.view.itemAtIndex(2)?.width > 0)
        const from = history.view.itemAtIndex(2).mapToItem(testCase, 60, 20)
        mousePress(testCase, from.x, from.y)
        for (const by of [10, 20, 30])
            mouseMove(testCase, from.x + by, from.y)
        verify(findChild(testCase.Window.contentItem, "pulledCommits").held)
        return history
    }
    // It opens the list, as Commands answers in the app.
    function openByPulling(body) {
        moveOver(body.toolbar.branch, 100, 20)
        tryCompare(Commands, "ran", ["branches"])
        Commands.asked("branches")
        const foldout = body.foldoutPlace.current
        tryVerify(() => foldout.opened)
        waitForPolish(testCase.Window.window)
        return foldout
    }
    // Where commits went in the history itself.
    function rearranged(history) { return history.model.asked.filter(what => what.startsWith("before") || what.startsWith("onto")) }
    function picks() { return CheckedOut.calls.filter(what => what.startsWith("pick")) }

    function test_commits_go_through_the_list_onto_a_branch() {
        const body = make(historyMaker)
        const history = pullCommit(body)
        const foldout = openByPulling(body)
        const list = findChild(foldout.contentItem, "branchList")
        const bow = list.view.itemAtIndex(1)
        moveOver(bow, 60, bow.height / 2)
        tryVerify(() => findChild(list, "dropMark").visible)
        release(bow, 60, bow.height / 2)
        compare(picks(), ["pick refs/heads/bow aaaaaaaa A longer <b>bow</b>"])
        compare(rearranged(history), [])
        tryCompare(body.foldoutPlace, "current", null)
    }
    function test_commits_that_miss_the_list_change_no_history_data() {
        return [{ tag: "over the history" }, { tag: "over the filter" }, { tag: "over the pull requests" }]
    }
    function test_commits_that_miss_the_list_change_no_history(data) {
        const body = make(historyMaker)
        const history = pullCommit(body)
        const foldout = openByPulling(body)
        let over = history.view.itemAtIndex(1)
        if (data.tag === "over the filter")
            over = findChild(foldout.contentItem, "branchFilter")
        if (data.tag === "over the pull requests") {
            foldout.showTab(true)
            over = findChild(foldout.contentItem, "branchList")
        }
        moveOver(over, 60, over.height / 2)
        wait(0)
        verify(!findChild(history, "dropMark").visible, "nothing is marked that takes nothing")
        release(over, 60, over.height / 2)
        compare([rearranged(history), picks()], [[], []])
        tryCompare(body.foldoutPlace, "current", null)
    }
    function test_commits_over_a_dialog_change_no_history() {
        const body = make(historyMaker)
        const history = pullCommit(body)
        const dialog = body.dialogPlace.open(plainMaker, {}, false)
        tryVerify(() => dialog.opened)
        const row = history.view.itemAtIndex(1)
        moveOver(row, 60, 20)
        release(row, 60, 20)
        compare(rearranged(history), [])
        dialog.close()
    }
    function test_esc_in_the_list_ends_the_pull() {
        const body = make(historyMaker)
        const history = pullCommit(body)
        openByPulling(body)
        keyClick(Qt.Key_Escape)
        tryCompare(body.foldoutPlace, "current", null)
        verify(!findChild(testCase.Window.contentItem, "pulledCommits").held)
        moveOver(body.toolbar.branch, 110, 20)
        wait(2 * Theme.dragOpenPause)
        compare(Commands.ran, ["branches"], "it does not open again")
        release(body.toolbar.branch, 110, 20)
        compare([rearranged(history), picks()], [[], []])
    }
    function test_the_list_goes_with_the_history_the_commits_came_from() {
        const body = make(historyMaker)
        pullCommit(body)
        openByPulling(body)
        body.sidebar = null
        tryCompare(body.foldoutPlace, "current", null)
        mouseRelease(testCase, width / 2, height / 2)
        compare(picks(), [])
    }

    // --- News ---

    function test_the_banner_is_what_rust_says() {
        const body = make(bodyMaker)
        const banner = findChild(body, "bannerPlace")
        compare(banner.height, 0)
        Notices.bannerText = "Merged <b>longer-bow</b>."
        Notices.bannerAction = "Undo"
        verify(banner.visible && banner.height >= 40)
        compare(findChild(banner, "bannerText").textFormat, Text.PlainText)
        // Until the buttons stand in their places.
        waitForRendering(body)
        mouseClick(findChild(banner, "bannerAction"))
        mouseClick(findChild(banner, "bannerClose"))
        compare(Notices.calls, ["act", "close"])
    }
    function test_what_happened_is_said() {
        const said = spyOn(findChild(make(bareMaker), "announcer"), "said")
        Shell.said("Pushed to origin.", false)
        compare([said.signalArguments[0][0], said.signalArguments[0][1]], ["Pushed to origin.", false])
    }
}
