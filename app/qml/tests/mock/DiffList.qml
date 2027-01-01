import QtQuick

// Stands in for the bridge's DiffList: a short diff, which a test can change, and what was asked of it.
ListModel {
    id: diff

    property string spot: ""
    property string state: "text"
    property string title: ""
    property string text: ""
    property string details: ""
    property list<string> notes: []
    property string folder: "crates/sails/"
    property string name: "mast.rs"
    property string change: "modified"
    property list<string> parts: []
    property int part: 0
    property int digits: 2
    property bool choosable: true
    property bool sideBySide: false
    property bool hideWhitespace: false
    property bool wraps: true
    property bool marks: true
    property bool whole: false
    property bool expandable: true
    property bool selecting: false
    property int found: 0
    property int foundAt: 0
    property bool foundMore: false
    property bool answered: false
    property string oldPicture: ""
    property string newPicture: ""
    property string oldSize: ""
    property string newSize: ""

    signal goTo(int row, bool centred)

    function showSideBySide(isOn: bool, top: int) { ask("side", isOn, top) }
    function showWhitespace(isShown: bool) { ask("whitespace", isShown) }
    function wrapLines(isOn: bool) { ask("wrap", isOn) }
    function showWhole(isOn: bool, top: int) { ask("whole", isOn, top) }
    function showPart(part: int) { ask("part", part) }
    function showAnyway() { ask("anyway") }
    function readAgain() { ask("again") }
    function getContents() { ask("contents") }
    function expand(row: int, how: string) { ask("expand", row, how) }
    function beginChoice(row: int, column: int): bool { ask("begin", row, column); return get(row).picked > 0 }
    function moveChoice(row: int) { ask("move", row) }
    function endChoice() { ask("end") }
    function dropChoice() { ask("drop") }
    function toggle(row: int, hunk: bool) { ask("toggle", row, hunk) }
    function discard(row: int, hunk: bool) { ask("discard", row, hunk) }
    function select(row: int, place: int, column: int, goesOn: bool) { ask("select", row, place, column, goesOn) }
    function selectWord(row: int, place: int, column: int) { ask("word", row, place, column) }
    function selectRows(from: int, to: int, column: int) { ask("rows", from, to, column) }
    function selectAll() { ask("all") }
    function selectNothing(): bool { ask("nothing"); return selecting }
    function copy() { ask("copy") }
    function search(text: string, top: int) { ask("search", text, top) }
    function searchOn(isForward: bool) { ask("on", isForward) }

    // Of the stand-in only.
    property var asked: []
    function ask(...what) { asked = [...asked, what.join(" ")] }
    function row(change: string, number: int, code: string, more: var): var {
        return Object.assign({
            head: false, columns: 1, heading: "", hidden: "", opens: "", change: change, oldNumber: change === "added" ? 0 : number,
            newNumber: change === "deleted" ? 0 : number, code: code, runs: [], picked: change === "same" ? 0 : 1, from: 0, to: 0, letters: code.length,
            otherChange: "", otherNumber: 0, otherCode: "", otherRuns: [], otherPicked: 0, otherFrom: 0, otherTo: 0, otherLetters: 0, bar: 1,
            spoken: "line " + number + ": " + code
        }, more ?? {})
    }
    function fill(count: int) {
        clear()
        append(row("same", 0, "", { head: true, heading: "fn sail", hidden: "40 lines hidden", opens: "up", bar: 0 }))
        append(row("same", 41, "let mast = 3;"))
        append(row("deleted", 42, "let sail = 1;"))
        append(row("added", 42, "let sail = 2;", { picked: 2, bar: 3 }))
        for (let number = 43; number < count; ++number)
            append(row("same", number, "line " + number))
    }
    Component.onCompleted: fill(46)
}
