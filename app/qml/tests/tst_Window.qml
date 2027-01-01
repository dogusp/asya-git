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
        WindowFrame.repositoryWidth = 480
        WindowFrame.worktreeWidth = 480
        WindowFrame.branchWidth = 480
        const body = make(bodyMaker, { width: 960 })
        const sync = body.toolbar.sync
        verify(sync.mapToItem(body, sync.width, 0).x <= 960)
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
