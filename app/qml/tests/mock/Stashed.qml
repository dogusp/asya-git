pragma Singleton

import QtQuick

// Stands in for the bridge's Stashed.
QtObject {
    property bool there: false
    property bool shown: false
    property string words: ""
    property string inTheWay: ""
    property string problem: ""
    property list<string> files: []
    property int current: -1

    // `shownChanged`, which tells of all of it, comes with `shown`.

    function show(isShown: bool) {
        shown = isShown
        current = isShown ? 0 : -1
        files = isShown ? ["bow.rs", "keel.rs"] : []
    }
    function look(place: int) { current = place }
    function restore() { calls = [...calls, "restore"] }
    function discard() { calls = [...calls, "discard"] }

    // Of the stand-in only.
    property var calls: []
    function reset() {
        there = false
        words = ""
        inTheWay = ""
        problem = ""
        show(false)
        calls = []
    }
}
