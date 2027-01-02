import QtQuick
import AsyaForGit

// The menus of docs/DESIGN.md §9. On macOS Qt puts them in the system's bar, and Settings, About and Exit in the app's own menu there.
MenuBar {
    id: bar

    // The keyboard is in the menus, so what had it before is still what Edit is about.
    readonly property bool engaged: focusedIndex >= 0 || [file, edit, view, repository, branch, help].some(menu => menu.visible)

    component Entry: CommandItem { inBar: true }

    Menu {
        id: file

        title: "&File"

        Entry { command: "new-repository" }
        Entry { command: "add-repository" }
        Entry { command: "clone-repository" }
        MenuSeparator {}
        Entry { command: "settings" }
        // Elsewhere the package brings it: `OFFERED` in src/terminal_command.rs.
        Entry { command: "terminal-command"; visible: Session.system === "macos" }
        MenuSeparator {}
        Entry { command: "exit" }
    }
    Menu {
        id: edit

        title: "&Edit"

        Entry { command: "undo" }
        Entry { command: "redo" }
        MenuSeparator {}
        Entry { command: "cut" }
        Entry { command: "copy" }
        Entry { command: "paste" }
        Entry { command: "select-all" }
        MenuSeparator {}
        Entry { command: "find" }
    }
    Menu {
        id: view

        title: "&View"

        Entry { command: "changes" }
        Entry { command: "history" }
        Entry { command: "repositories" }
        Entry { command: "worktrees" }
        Entry { command: "branches" }
        MenuSeparator {}
        Entry { command: "go-to-summary" }
        Entry { command: "stashed-changes" }
        Entry { command: "filter-changes" }
        MenuSeparator {}
        Entry { command: "full-screen" }
        MenuSeparator {}
        Entry { command: "text-usual" }
        Entry { command: "text-larger" }
        Entry { command: "text-smaller" }
        MenuSeparator {}
        Entry { command: "pane-wider" }
        Entry { command: "pane-narrower" }
    }
    Menu {
        id: repository

        title: "&Repository"

        Entry { command: "push" }
        Entry { command: "pull" }
        Entry { command: "fetch" }
        Entry { command: "remove-repository" }
        MenuSeparator {}
        Entry { command: "view-at-service" }
        Entry { command: "open-terminal" }
        Entry { command: "show-in-folder" }
        Entry { command: "open-editor" }
        Entry { command: "open-other-editor" }
        MenuSeparator {}
        Entry { command: "create-issue" }
        MenuSeparator {}
        Entry { command: "new-worktree" }
        MenuSeparator {}
        Entry { command: "update-submodules" }
        Entry { command: "get-large-files" }
        Entry { command: "bring-back" }
        Entry { command: "repository-settings" }
    }
    Menu {
        id: branch

        title: "&Branch"

        Entry { command: "new-branch" }
        Entry { command: "rename-branch" }
        Entry { command: "delete-branch" }
        MenuSeparator {}
        Entry { command: "discard-all" }
        Entry { command: "stash-all" }
        MenuSeparator {}
        Entry { command: "update-from-default" }
        Entry { command: "compare-to-branch" }
        Entry { command: "merge" }
        Entry { command: "squash-and-merge" }
        Entry { command: "rebase" }
        MenuSeparator {}
        Entry { command: "compare-at-service" }
        Entry { command: "branch-at-service" }
        Entry { command: "preview-pull-request" }
        Entry { command: "pull-request" }
    }
    Menu {
        id: help

        title: "&Help"

        Entry { command: "guide" }
        Entry { command: "shortcuts" }
        MenuSeparator {}
        Entry { command: "report-problem" }
        Entry { command: "show-logs" }
        MenuSeparator {}
        Entry { command: "about" }
    }
}
