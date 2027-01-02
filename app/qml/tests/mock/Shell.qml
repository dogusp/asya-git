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
    function countDropped(list: string): int { return list.split("\n").filter(line => line.startsWith("file:///")).length }
    function isDroppedFromElsewhere(list: string): bool { return countDropped(list) === 0 && list.startsWith("file://") }
    function openDropped(list: string) { dropped = [...dropped, list] }
    function mayClose(): bool { return running.length === 0 }
    function stopRunning() { stopped = true }

    // Of the stand-in only. What its sign-in offers:
    property list<string> offered: ["github", "gitlab", "bitbucket", "bitbucket-data-center"]
    property string copied: ""
    property bool stopped: false
    property var dropped: []
    function reset() {
        copied = ""
        dropped = []
        running = []
        stopped = false
        problem = ""
    }
}
