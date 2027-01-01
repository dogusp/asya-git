import QtQuick

// Stands in for the bridge's CommitWording.
QtObject {
    property string title: "Squash 2 commits"
    property string button: "Squash"
    property string summary: "A longer bow"
    property string description: "A mast"
    property bool pushed: true
    property bool busy: false

    signal finished()

    function save(summary: string, description: string) {
        saved = [summary, description]
        busy = true
    }

    // Of the stand-in only.
    property var saved: []
}
