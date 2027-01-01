import QtQuick

// Stands in for the bridge's BranchChoices.
ListModel {
    id: model

    property bool localOnly: false

    function filter(text: string) { asked = [...asked, "filter " + text] }
    function choose(row: int) { asked = [...asked, "choose " + row] }
    function cherryPick(row: int, commits: string) { asked = [...asked, "pick " + row + " " + commits] }

    // Of the stand-in only.
    property var asked: []

    ListElement { group: "Default branch"; name: "trunk"; when: "1 day ago" }
    ListElement { group: "Other"; name: "bow"; when: "2 days ago" }
}
