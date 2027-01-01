pragma Singleton

import QtQuick

// Stands in for the bridge's CheckedOut. What the stand-ins of lists, forms and previews are asked is noted here too.
QtObject {
    property string branch: "trunk"
    property string caption: "Current branch"
    property string worktree: "Main"
    property bool waits: false
    property string title: ""
    property string words: ""
    property string ours: ""
    property string theirs: ""
    property bool canGoOn: false
    property bool canSkip: false
    property string stuck: ""

    signal shownChanged()

    function goOn() { note("go on") }
    function skip() { note("skip") }
    function giveUp() { note("give up") }
    function cleanUp() { note("clean up") }

    // Of the stand-in only.
    property var calls: []
    function note(text: string) { calls = [...calls, text] }
    function rebase() {
        waits = canGoOn = canSkip = true
        title = "Rebasing bow"
        words = "It waits."
        ours = "Keep the other branch"
        theirs = "Take your commit"
    }
    function reset() {
        branch = "trunk"
        caption = "Current branch"
        worktree = "Main"
        waits = canGoOn = canSkip = false
        title = words = ours = theirs = stuck = ""
        calls = []
    }
}
