import QtQuick

// Stands in for the bridge's ItemList.
ListModel {
    id: model

    property string found: ""
    property bool filtered: false
    property int first: -1
    property bool loading: false
    property bool partial: false
    property string problem: ""
    property bool needsSignIn: false
    property bool hasFailed: false
    property bool saving: false
    property string saved: ""
    property string unsaved: ""

    signal shownChanged()

    function load(what: string, subject: string) { of = what; hasFailed = what === "checks"; fill(""); CheckedOut.note(("load " + what + " " + subject).trim()) }
    function runFailedAgain() { CheckedOut.note("run failed again") }
    function filter(text: string) { filtered = text.length > 0; fill(text) }
    function act(key: string, verb: string) { CheckedOut.note(verb + " " + key) }
    function cherryPick(key: string, commits: string) { CheckedOut.note("pick " + key + " " + commits) }
    function save(key: string, folder: string) {
        CheckedOut.note("save " + key + " " + folder)
        if (folder === "/slow")
            saving = true
        else
            saved = "Saved as " + folder + "/bow.txt."
        shownChanged()
    }
    function stopSaving() {
        CheckedOut.note("stop saving")
        saving = false
        shownChanged()
    }
    function placeOf(key: string): int { return places.indexOf(key) }
    function signIn() { CheckedOut.note("sign in") }

    // Of the stand-in only.
    property string of: ""
    property var places: []
    readonly property var all: ({
        "branches": [["refs/heads/trunk", "Default branch", "trunk", "local default", true], ["refs/heads/bow", "Recent branches", "bow", "local online", false], ["refs/remotes/origin/sail", "Other branches", "origin/sail", "remote online", false]],
        "pulls": [["7", "", "A longer bow", "", false]],
        "worktrees": [["/boats/lamp", "Main worktree", "lamp", "main here", true], ["/boats/bow", "Linked worktrees", "bow", "", false], ["/boats/gone", "Linked worktrees", "gone", "missing", false]],
        "conflicts": [["hull.txt", "", "hull.txt", "lines", false], ["keel.png", "", "keel.png", "", false], ["mast.txt", "", "mast.txt", "staged", false]],
        "checks": [["1", "", "Build · test", "page again failed", false], ["2", "", "Build · lint", "page", false]],
        "operations": [["8", "", "Merged on bow", "back", false], ["7", "", "Force pushed", "", false]],
        "kept": [["abc", "Commits", "A longer bow", "commit", false], ["def:bow.txt", "Files as they were", "bow.txt", "save", false]]
    })
    function fill(text: string) {
        clear()
        const rows = (all[of] ?? []).filter(row => row[2].includes(text))
        for (const [key, group, name, traits, here] of rows)
            append({ key: key, group: group, name: name, note: "2 days ago", glyph: "branch", here: here, ahead: 0, behind: 0, traits: traits, spoken: name })
        places = rows.map(row => row[0])
        first = count > 0 ? 0 : -1
        found = count + " found"
        shownChanged()
    }
}
