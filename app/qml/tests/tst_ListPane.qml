import QtQuick
import QtTest
import AsyaForGit

TestCase {
    id: testCase

    name: "ListPane"
    width: 500
    height: 500
    visible: true
    when: windowShown

    property var asked: []

    function init() { asked = []; mouseMove(testCase, width - 1, height - 1) }
    function cleanup() { Session.reset() }

    ListModel { id: branches }
    Component {
        id: paneMaker

        Item {
            property alias pane: pane
            property alias filter: filter

            width: 280
            height: 340

            SearchField { id: filter; width: parent.width; list: pane }
            ListPane {
                id: pane

                y: 40
                width: 280
                height: 300
                name: "Branches"
                model: branches
                emptyText: "No branches found"
                menu: Menu { title: "Branch"; MenuItem { text: "Rename…" } }
                delegate: ListRow {
                    id: row

                    required property string title

                    spoken: title
                    CheckBox { x: 200; anchors.verticalCenter: parent.verticalCenter; objectName: "include"; inRow: true; spoken: "Include " + row.title; onAsked: testCase.asked.push(row.title) }
                    Label { anchors.verticalCenter: parent.verticalCenter; text: row.title; color: row.ink }
                }
            }
        }
    }
    Component {
        id: wordsMaker

        ListPane {
            width: 280
            height: 300
            name: "Files"
            model: ["lamp", "wick"]
            delegate: ListRow {
                required property string modelData

                spoken: modelData
            }
        }
    }
    Component { id: spyMaker; SignalSpy {} }
    Component { id: dragMaker; Item { width: 10; height: 10; Drag.keys: ["commit"]; Drag.active: false } }

    function make(count) {
        branches.clear()
        for (let index = 0; index < count; ++index)
            branches.append({ title: "branch-" + index, group: index < 2 ? "Recent" : "Other" })
        const holder = createTemporaryObject(paneMaker, testCase)
        verify(holder)
        waitForRendering(holder)
        return holder
    }
    function spyOn(target, name) { return createTemporaryObject(spyMaker, testCase, { target: target, signalName: name }) }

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

    function test_only_rows_in_sight_are_made() {
        const pane = make(10000).pane
        verify(pane.view.contentItem.children.length < 60, pane.view.contentItem.children.length)
        pane.goTo(9999, ListPane.Only)
        tryVerify(() => pane.view.currentItem?.spoken === "branch-9999")
    }
    function test_a_list_of_words_has_no_headings() {
        const pane = createTemporaryObject(wordsMaker, testCase)
        waitForRendering(pane)
        compare(pane.count, 2)
        compare(pane.view.itemAtIndex(0).y, 0)
        compare(pane.view.itemAtIndex(1).y, pane.view.itemAtIndex(0).height)
    }
    function test_arrows_home_end_and_pages() {
        const pane = make(100).pane
        const chosen = spyOn(pane, "chosen")
        pane.forceActiveFocus(Qt.TabFocusReason)
        compare(pane.currentIndex, 0)
        verify(pane.view.currentItem.activeFocus)
        verify(findChild(pane.view.currentItem, "focusRing").shown)
        for (const step of [[Qt.Key_Down, 1], [Qt.Key_Up, 0], [Qt.Key_Up, 0], [Qt.Key_End, 99], [Qt.Key_Down, 99], [Qt.Key_Home, 0], [Qt.Key_PageDown, pane.rowsInSight], [Qt.Key_PageUp, 0]]) {
            keyClick(step[0])
            compare(pane.currentIndex, step[1])
        }
        compare(chosen.count, 8)
        compare(chosen.signalArguments[0][1], ListPane.Only)
    }
    function test_enter_and_double_click_open() {
        const pane = make(10).pane
        const opened = spyOn(pane, "opened")
        const tapped = spyOn(pane, "tapped")
        pane.forceActiveFocus(Qt.TabFocusReason)
        keyClick(Qt.Key_Return)
        compare(opened.signalArguments[0][0], 0)
        doubleTap(pane.view.itemAtIndex(2), 50, 10, "rowTaps")
        compare(opened.signalArguments[1][0], 2)
        compare(tapped.count, 1)
        verify(!findChild(pane.view.currentItem, "focusRing").shown, "by pointer no ring")
    }
    function test_several_are_asked_for() {
        const pane = make(10).pane
        pane.extended = true
        const chosen = spyOn(pane, "chosen")
        const all = spyOn(pane, "allChosen")
        mouseClick(pane, 50, 10)
        mouseClick(pane, 50, 34 * 3 + 10, Qt.LeftButton, Qt.ShiftModifier)
        mouseClick(pane, 50, 34 * 5 + 10, Qt.LeftButton, Qt.ControlModifier)
        compare(chosen.signalArguments.map(args => [args[0], args[1]]), [[0, ListPane.Only], [3, ListPane.Range], [5, ListPane.Toggle]])
        keyClick(Qt.Key_Down, Qt.ShiftModifier)
        compare(chosen.signalArguments[3][1], ListPane.Range)
        keyClick(Qt.Key_Down, Qt.ControlModifier)
        compare(chosen.count, 4, "only the keyboard moves")
        keyClick(Qt.Key_Space, Qt.ControlModifier)
        compare([chosen.signalArguments[4][0], chosen.signalArguments[4][1]], [7, ListPane.Toggle])
        keyClick(Qt.Key_A, Qt.ControlModifier)
        compare(all.count, 1)
        verify(!pane.view.currentItem.chosen, "the model says what is chosen")
    }
    // A row that goes out of sight is used again for another file. Were the keyboard in its box, Space would then act on that one.
    function test_space_acts_on_the_current_row_after_rows_were_used_again() {
        const pane = make(1000).pane
        const toggled = spyOn(pane, "toggled")
        const chosen = spyOn(pane, "chosen")
        mouseClick(pane, 50, 34 + 10)
        const box = findChild(pane.view.currentItem, "include")
        mouseClick(box)
        compare(asked, ["branch-1"])
        verify(pane.view.currentItem.activeFocus && !box.activeFocus)
        for (const place of [500, 999, 300]) {
            pane.view.positionViewAtIndex(place, ListView.Center)
            waitForRendering(pane)
            keyClick(Qt.Key_Space)
            compare(toggled.signalArguments[toggled.count - 1][0], 1)
        }
        compare([toggled.count, asked.length, pane.currentIndex, chosen.count], [3, 1, 1, 1])
        keyClick(Qt.Key_End)
        keyClick(Qt.Key_Space)
        compare(toggled.signalArguments[3][0], 999)
    }
    function test_letters_are_one_word_until_a_pause() {
        const pane = make(10).pane
        const typed = spyOn(pane, "typed")
        pane.forceActiveFocus(Qt.TabFocusReason)
        keyClick("b")
        keyClick("r")
        compare([typed.signalArguments[0][0], typed.signalArguments[1][0]], ["b", "br"])
        tryCompare(pane, "letters", "", 3000)
    }
    function test_with_a_filter_letters_go_there_and_arrows_come_back() {
        const holder = make(10)
        const pane = holder.pane
        const said = spyOn(pane, "said")
        const opened = spyOn(pane, "opened")
        pane.filter = holder.filter
        pane.forceActiveFocus(Qt.TabFocusReason)
        keyClick("m")
        compare(holder.filter.text, "m")
        verify(holder.filter.input.activeFocus)
        keyClick(Qt.Key_Down)
        compare(pane.currentIndex, 1)
        verify(holder.filter.input.activeFocus)
        tryCompare(said, "count", 1)
        compare(said.signalArguments[0][0], "branch-1")
        keyClick(Qt.Key_Return)
        compare(opened.signalArguments[0][0], 1)
    }
    function test_the_menu_of_a_row_data() {
        return [{ tag: "menu key", key: Qt.Key_Menu, modifiers: Qt.NoModifier }, { tag: "Shift+F10", key: Qt.Key_F10, modifiers: Qt.ShiftModifier }, { tag: "right click", key: 0, modifiers: 0 }]
    }
    function test_the_menu_of_a_row(data) {
        const pane = make(10).pane
        pane.forceActiveFocus(Qt.TabFocusReason)
        keyClick(Qt.Key_Down)
        if (data.key !== 0)
            keyClick(data.key, data.modifiers)
        else
            mouseClick(pane, 60, 34 * 4 + 10, Qt.RightButton)
        tryVerify(() => !pane.view.activeFocus)
        compare(pane.menuIndex, data.key !== 0 ? 1 : 4)
        compare(pane.currentIndex, pane.menuIndex)
        keyClick(Qt.Key_Escape)
        tryVerify(() => pane.view.activeFocus)
    }
    function test_groups_and_an_empty_list() {
        const pane = make(4).pane
        pane.groupRole = "group"
        waitForRendering(pane)
        tryVerify(() => pane.view.itemAtIndex(2).y > 34 * 2 + 20)
        verify(!findChild(pane, "emptyText").visible)
        branches.clear()
        tryVerify(() => findChild(pane, "emptyText").visible)
        compare(pane.view.Accessible.description, "No branches found")
        pane.forceActiveFocus(Qt.TabFocusReason)
        for (const key of [Qt.Key_Down, Qt.Key_Return, Qt.Key_Space, Qt.Key_Menu])
            keyClick(key)
        pane.extended = true
        keyClick(Qt.Key_Down, Qt.ControlModifier)
        compare(pane.currentIndex, -1)
    }
    function test_a_row_is_drawn_and_spoken() {
        const pane = make(4).pane
        mouseClick(pane, 50, 10)
        const row = pane.view.currentItem
        compare([row.height, row.Accessible.role, row.Accessible.name], [34, Accessible.ListItem, "branch-0"])
        verify(row.chosen && row.Accessible.selected)
        verify(Qt.colorEqual(row.ink, Theme.accentOn))
        const other = pane.view.itemAtIndex(1)
        verify(!other.Accessible.selected)
        verify(Qt.colorEqual(other.ink, Theme.text))
        Session.textScale = 2.0
        compare(row.height, 68)
    }
    function test_drops_data() {
        return [{ tag: "before", y: 2, place: ListPane.Before }, { tag: "on", y: 17, place: ListPane.On }, { tag: "after", y: 32, place: ListPane.After }]
    }
    function test_drops(data) {
        const pane = make(10).pane
        const dropped = spyOn(pane, "dropped")
        const item = createTemporaryObject(dragMaker, pane)
        item.x = 40
        item.y = 34 * 3 + data.y
        item.Drag.start()
        item.y += 0.5
        item.Drag.drop()
        compare(dropped.count, 0, "it takes nothing unless it is told to")
        pane.dropKeys = ["commit"]
        pane.dropsBetween = true
        item.y = 34 * 3 + data.y
        item.Drag.start()
        item.y += 0.5
        verify(findChild(pane, "dropMark").visible)
        item.Drag.drop()
        compare(dropped.count, 1)
        compare([dropped.signalArguments[0][0], dropped.signalArguments[0][1]], [3, data.place])
        verify(!findChild(pane, "dropMark").visible)
    }

    Component {
        id: boatsMaker

        ListPane {
            width: 280
            height: 300
            name: "Boats"
            dropKeys: ["commit"]
            model: ListModel {
                ListElement { boat: "bow" }
                ListElement { boat: "keel" }
                ListElement { boat: "mast" }
            }
            delegate: ListRow {
                required property string boat

                identity: boat
                spoken: boat
            }
        }
    }
    function test_what_moved_under_a_resting_pointer_takes_no_drop_data() {
        return [
            { tag: "the row went", change: (model) => model.remove(1), y: 0, count: 0 },
            { tag: "and then it moved", change: (model) => model.remove(1), y: 1, count: 1, boat: "mast" },
            { tag: "a row behind it", change: (model) => model.append({ boat: "sail" }), y: 0, count: 1, boat: "keel" },
            { tag: "another row in its place", change: (model) => model.insert(0, { boat: "anchor" }), y: 0, count: 0 }
        ]
    }
    function test_what_moved_under_a_resting_pointer_takes_no_drop(data) {
        const pane = createTemporaryObject(boatsMaker, testCase)
        waitForRendering(pane)
        const dropped = spyOn(pane, "dropped")
        const item = createTemporaryObject(dragMaker, pane)
        item.x = 40
        item.y = 34 + 16
        item.Drag.start()
        item.y += 1
        tryVerify(() => findChild(pane, "dropMark").visible)
        // Qt tells of a movement with the next event.
        wait(0)
        data.change(pane.model)
        pane.view.forceLayout()
        wait(0)
        item.y += data.y
        item.Drag.drop()
        compare(dropped.count, data.count)
        if (data.count > 0)
            compare(pane.model.get(dropped.signalArguments[0][0]).boat, data.boat)
    }
}
