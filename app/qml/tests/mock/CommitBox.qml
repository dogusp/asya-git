pragma Singleton

import QtQuick

// Stands in for the bridge's CommitBox.
QtObject {
    property string words: "Commit 2 files to"
    property string branch: "main"
    property string reason: "Write a summary first"
    property string suggested: ""
    property list<string> warnings: []
    property bool noIdentity: false
    property string author: "Mara Lind"
    property string authorPicture: ""
    property bool unknownAddress: false
    property list<string> hookLines: []
    property bool hookRuns: false
    property list<string> coAuthors: []
    property bool waiting: false
    property bool canAmend: true
    property bool amending: false
    property bool withoutHooks: false
    property bool signOff: false
    property bool empty: false
    property string lastSummary: ""
    property string lastWhen: ""

    signal shownChanged()
    signal filled(string summary, string description)
    signal another()
    signal again()

    function fill() { filled(draft[0], draft[1]) }
    function typed(summary: string, description: string) {
        draft = [summary, description]
        reason = summary.length > 0 ? "" : "Write a summary first"
    }
    function addCoAuthor(person: string): string {
        if (!person.includes("@"))
            return "Write it as Name <address>"
        coAuthors = [...coAuthors, person]
        return ""
    }
    function removeCoAuthor(place: int) { coAuthors = coAuthors.filter((_, index) => index !== place) }
    function setOption(name: string, isOn: bool) { calls = [...calls, name + " " + isOn] }
    function commit(hidden: int) { calls = [...calls, "commit " + hidden] }
    function giveUp() { calls = [...calls, "give up"] }
    function undo() { calls = [...calls, "undo"] }

    // Of the stand-in only.
    property var calls: []
    property var draft: ["", ""]
    function reset() {
        draft = ["", ""]
        reason = "Write a summary first"
        warnings = []
        coAuthors = []
        waiting = false
        unknownAddress = false
        hookLines = []
        hookRuns = false
        lastSummary = ""
        lastWhen = ""
        calls = []
    }
}
