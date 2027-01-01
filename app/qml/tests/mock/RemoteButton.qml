pragma Singleton

import QtQuick

// Stands in for the bridge's RemoteButton.
QtObject {
    property string kind: ""
    property string action: "Fetch"
    property string below: "No repository is open"
    property int ahead: 0
    property int behind: 0
    property bool usable: false
    property bool running: false
    property real progress: -1
    property bool canForce: false

    signal shownChanged()

    function press() { calls = [...calls, "press"] }
    function forcePush() { calls = [...calls, "force push"] }
    function stop() { calls = [...calls, "stop"] }

    // Of the stand-in only.
    property var calls: []
    function reset() {
        kind = ""
        action = "Fetch"
        below = "No repository is open"
        ahead = 0
        behind = 0
        usable = false
        running = false
        progress = -1
        canForce = false
        calls = []
    }
}
