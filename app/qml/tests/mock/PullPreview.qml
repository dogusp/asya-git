import QtQuick

// Stands in for the bridge's PullPreview: two files, of which one is in conflict with another branch than the default one.
ListModel {
    id: model

    property string title: "Preview pull request"
    property string branch: "longer-bow"
    property string target: "trunk"
    property string counts: "3 commits · 2 files"
    property int added: 61
    property int removed: 12
    property string words: "It can be merged without conflicts."
    property bool warns: false
    property bool mergeable: true
    property bool loading: false
    property string problem: ""
    property int current: 0
    property string action: "Create it at GitHub"
    property string reason: ""

    signal shownChanged()

    function goInto(reference: string) {
        CheckedOut.note("into " + reference)
        target = reference.split("/").pop()
        words = "1 file conflicts with " + target + ". This can be solved later too."
        warns = true
        mergeable = false
        current = 0
        shownChanged()
    }
    function choose(row: int) { current = row; shownChanged() }
    function begin() { CheckedOut.note("begin") }

    // Of the stand-in only.
    function fail(text: string) {
        problem = text
        reason = "It could not be compared"
        words = counts = ""
        current = -1
        clear()
        shownChanged()
    }

    ListElement { folder: "sails/"; name: "mast.rs"; change: "modified"; added: 60; removed: 12; spoken: "sails/mast.rs, modified" }
    ListElement { folder: ""; name: "<b>keel</b>.rs"; change: "conflicted"; added: 1; removed: 0; spoken: "<b>keel</b>.rs, modified, in conflict" }
}
