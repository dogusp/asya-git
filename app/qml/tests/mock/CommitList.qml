import QtQuick

// Stands in for the bridge's CommitList: four commits, and what was asked of it.
ListModel {
    id: model

    property string state: "ready"
    property string text: ""
    property bool cutOff: false
    property bool looking: false
    property bool absolute: false
    property bool comparing: false
    property string other: ""
    property string here: "main"
    property int side: 0
    property int behind: 0
    property int ahead: 0
    property string foresight: ""
    property bool mergeable: false
    property bool warns: false
    property int chosenCount: 1
    property bool limited: false
    property bool rearrangeable: true
    property string whyNotRewrite: ""
    property string whyNotReset: ""
    property bool hasRemote: true

    signal placed(int top, int current, bool follows)

    function see(first: int, last: int) { seen = [first, last] }
    function choose(row: int, how: int) {
        ask("choose", row, how)
        for (let index = 0; index < count; ++index)
            setProperty(index, "picked", how === 2 ? index <= row : index === row)
        chosenCount = how === 2 ? row + 1 : 1
    }
    function lookFor(words: string) { ask("look", words) }
    function showSide(side: int) { ask("side", side) }
    function endComparing() { ask("end") }
    function merge() { ask("merge") }
    function act(what: string, commit: string) { ask("act", what, commit) }
    function putBefore(row: int) { ask("before", row) }
    function shift(by: int) { ask("shift", by) }
    function squashOnto(row: int) { ask("onto", row) }
    function chosenCommits(): string { return "aaaaaaaa A longer <b>bow</b>" }
    function deleteTag(name: string) { ask("delete", name) }
    function pushTag(name: string) { ask("push tag", name) }
    function tick() { ask("tick") }

    // Of the stand-in only.
    property var asked: []
    property var seen: []
    function ask(...what) { asked = [...asked, what.join(" ")] }

    ListElement { ready: true; commitId: "aaaaaaaa"; summary: "A longer <b>bow</b>"; person: "Mara Lind"; picture: ""; when: "4 minutes ago"; made: 0; tags: ""; notPushed: true; merge: false; picked: true; spoken: "A longer bow" }
    ListElement { ready: true; commitId: "bbbbbbbb"; summary: "Merge the mast"; person: "Ilse Ek"; picture: ""; when: "2 hours ago"; made: 0; tags: ""; notPushed: false; merge: true; picked: false; spoken: "Merge the mast" }
    ListElement { ready: true; commitId: "cccccccc"; summary: "Sails"; person: "Mara Lind"; picture: ""; when: "1 day ago"; made: 0; tags: "v1.2\nv1.3"; notPushed: false; merge: false; picked: false; spoken: "Sails" }
    ListElement { ready: false; commitId: ""; summary: ""; person: ""; picture: ""; when: ""; made: 0; tags: ""; notPushed: false; merge: false; picked: false; spoken: "Reading this commit" }
}
