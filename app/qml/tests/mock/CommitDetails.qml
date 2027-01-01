import QtQuick

// Stands in for the bridge's CommitDetails: a commit with two files.
ListModel {
    id: model

    property string state: "one"
    property string summary: "A longer <b>bow</b>"
    property string body: "It cuts the waves."
    property string person: "Mara Lind"
    property string email: "mara@boats.example"
    property string picture: ""
    property string committer: ""
    property string coAuthors: "Ilse Ek"
    property string when: "4 minutes ago"
    property real time: 0
    property string commitId: "aaaaaaaabbbb"
    property string shortId: "aaaaaaa"
    property list<string> tags: ["v1.2"]
    property string signature: ""
    property bool signatureWarns: false
    property int files: 2
    property int added: 3
    property int removed: 1
    property int current: 0
    property string text: ""

    function choose(row: int) { current = row }
    function tick() {}

    // Of the stand-in only.
    ListElement { folder: "sails/"; name: "mast.rs"; change: "modified"; added: 3; removed: 1; spoken: "sails/mast.rs, modified" }
    ListElement { folder: ""; name: "keel.rs"; change: "added"; added: 0; removed: 0; spoken: "keel.rs, added" }
}
