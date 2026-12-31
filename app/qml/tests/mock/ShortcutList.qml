import QtQuick

// Stands in for the bridge's ShortcutList, with its roles.
ListModel {
    ListElement { command: "new-repository"; menu: "File"; title: "New repository…"; keys: "Ctrl+N"; also: ""; usable: true }
    ListElement { command: "text-larger"; menu: "View"; title: "Larger text"; keys: "Ctrl++"; also: "Ctrl+="; usable: true }
    ListElement { command: "push"; menu: "Repository"; title: "Push"; keys: "Ctrl+P"; also: ""; usable: false }
    ListElement { command: "remove-repository"; menu: "Repository"; title: "Remove…"; keys: "Ctrl+Backspace"; also: ""; usable: true }
    ListElement { command: "discard-all"; menu: "Branch"; title: "Discard all changes…"; keys: "Ctrl+Shift+Backspace"; also: ""; usable: true }
    ListElement { command: "branches"; menu: "View"; title: "Branches"; keys: "Ctrl+B"; also: ""; usable: true }
}
