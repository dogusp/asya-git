pragma Singleton

import QtQuick

// Stands in for the bridge's Commands: every command can be used, unless a test says otherwise with `set`.
QtObject {
    id: commands

    property var entries: all()

    signal asked(string name)

    function run(name: string) { ran = [...ran, name] }
    function reportEditor(facts: list<string>) { editor = facts.join(" ") }

    // Of the stand-in only.
    readonly property list<string> names: [
        "new-repository", "add-repository", "clone-repository", "settings", "terminal-command", "exit",
        "undo", "redo", "cut", "copy", "paste", "select-all", "find",
        "changes", "history", "repositories", "worktrees", "branches", "go-to-summary", "stashed-changes", "filter-changes", "full-screen",
        "text-usual", "text-larger", "text-smaller", "pane-wider", "pane-narrower",
        "push", "pull", "fetch", "remove-repository", "view-at-service", "open-terminal", "show-in-folder", "open-editor", "open-other-editor",
        "create-issue", "new-worktree", "update-submodules", "get-large-files", "bring-back", "repository-settings",
        "new-branch", "rename-branch", "delete-branch", "discard-all", "stash-all", "update-from-default", "compare-to-branch", "merge",
        "squash-and-merge", "rebase", "compare-at-service", "branch-at-service", "preview-pull-request", "pull-request",
        "guide", "shortcuts", "report-problem", "show-logs", "about"
    ]
    readonly property var keys: ({ "new-repository": "Ctrl+N", "text-larger": "Ctrl++", "branches": "Ctrl+B", "full-screen": "F11" })
    property var ran: []
    property string editor: ""

    function all(): var {
        const table = {}
        for (const name of names)
            table[name] = { text: name, subject: "", keys: keys[name] ?? "", usable: true, reason: "", markable: name === "full-screen", marked: false }
        return table
    }
    function set(name: string, change: var) {
        const table = Object.assign({}, entries)
        table[name] = Object.assign({}, table[name], change)
        entries = table
    }
    function reset() {
        entries = all()
        ran = []
        editor = ""
    }
}
