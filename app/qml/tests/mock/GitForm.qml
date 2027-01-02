import QtQuick

// Stands in for the bridge's GitForm.
QtObject {
    property string usualName: ""
    property string usualFolder: ""
    property string about: ""
    property string becomes: ""
    property string nameProblem: ""
    property string problem: ""
    property list<string> known: []
    property bool ready: false
    property bool busy: false

    signal shownChanged()
    signal finished()

    function begin(kind: string, start: string) {
        CheckedOut.note("begin " + kind + " " + start)
        usualName = kind === "rename" ? "bow" : kind === "worktree" ? start.split("/").pop() : ""
        usualFolder = kind === "move" ? start : ""
        known = kind === "fork" ? ["mara", "harbour"] : []
        ready = kind === "fork" || kind === "move"
    }
    function check(name: string) {
        nameProblem = name === "trunk" ? "There is a branch of this name already." : ""
        ready = name.length > 0 && nameProblem.length === 0
        usualFolder = "/boats/lamp-" + name
    }
    function submit(text: string, folder: string, goes: bool) {
        CheckedOut.note("submit " + [text, folder, goes].join("|"))
        if (fails)
            return
        finished()
    }
    function stop() { CheckedOut.note("stop") }

    // Of the stand-in only.
    property bool fails: false
}
