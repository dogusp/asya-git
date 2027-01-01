pragma Singleton

import QtQuick

// Stands in for the bridge's ChangeList.
ListModel {
    id: model

    property bool ready: true
    property bool clean: false
    property int total: 3
    property string found: "3 files"
    property int tick: 2
    property int current: 0
    property int selected: 1
    property string path: "src/bow.rs"
    property string folder: "src"
    property string ending: "rs"
    property int hidden: 0
    property int menuCount: 0
    property bool canIgnore: false
    property bool menuCanOpen: true
    property bool canOpen: true

    signal shownChanged()

    function filter(text: string, isNew: bool, changed: bool, deleted: bool, chosen: bool) { note(["filter", text, isNew, changed, deleted, chosen]) }
    function choose(row: int, choice: int) { note(["choose", row, choice]) }
    function chooseAll() { note(["choose all"]) }
    function include(row: int, isIncluded: bool) { note(["include", row, isIncluded]) }
    function toggle(row: int) { note(["toggle", row]) }
    function includeAll(isIncluded: bool) { note(["include all", isIncluded]) }
    function menuOpens() { menuCount = selected; note(["menu of", selected]) }
    function openSelected() { note(["open selected"]) }
    function discard() { note(["discard"]) }
    function ignore(what: string) { note(["ignore", what]) }
    function openOutside(program: string) { note(["open", program]) }

    // Of the stand-in only.
    property var calls: []
    function note(words: var) { calls = [...calls, words.join(" ")] }
    function reset() {
        ready = true
        clean = false
        current = 0
        selected = 1
        menuCount = 0
        hidden = 0
        canIgnore = false
        menuCanOpen = true
        canOpen = true
        calls = []
    }

    ListElement { folder: "src/"; name: "bow.rs"; before: ""; change: "modified"; submodule: ""; tick: 1; selected: true; path: "src/bow.rs"; spoken: "src/bow.rs, modified, included" }
    ListElement { folder: "src/"; name: "<b>keel</b>.rs"; before: "src/old.rs"; change: "renamed"; submodule: ""; tick: 2; selected: false; path: "src/keel.rs"; spoken: "src/<b>keel</b>.rs, renamed, before: src/old.rs, partly included" }
    ListElement { folder: ""; name: "a-very-long-name-that-does-not-fit-into-any-sidebar-of-the-window.txt"; before: ""; change: "added"; submodule: ""; tick: 0; selected: false; path: "long.txt"; spoken: "a very long name, added, not included" }
}
