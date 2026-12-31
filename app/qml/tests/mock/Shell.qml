pragma Singleton

import QtQuick

// Stands in for the bridge's Shell.
QtObject {
    property string version: "1.0.0"
    property string problem: ""
    property list<string> running: []

    signal said(string text, bool urgent)
    signal quitAsked()

    function copy(text: string) { copied = text }
    function mayClose(): bool { return running.length === 0 }
    function stopRunning() { stopped = true }

    // Of the stand-in only.
    property string copied: ""
    property bool stopped: false
    function reset() {
        copied = ""
        running = []
        stopped = false
        problem = ""
    }
}
