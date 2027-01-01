import QtQuick

// Stands in for the bridge's JoinPreview.
QtObject {
    property string branch: "trunk"
    property string words: ""
    property list<string> files: []
    property bool warns: false
    property bool can: false
    property bool loading: false

    signal shownChanged()

    function look(how: string, branch: string) {
        CheckedOut.note("look " + how + " " + branch)
        can = branch !== "refs/heads/trunk"
        words = can ? "3 commits, no conflicts." : "Up to date already."
    }
    function go() { CheckedOut.note("go") }
}
