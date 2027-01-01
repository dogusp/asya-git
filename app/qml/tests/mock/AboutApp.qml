import QtQuick

// Stands in for the bridge's AboutApp.
QtObject {
    property string version: "1.0.0"
    property list<string> licences: ["One", "Two"]

    property string news: ""
    property bool newer: false
    property bool looking: false

    signal shownChanged()

    function lookNow() {
        newer = true
        news = "Version 1.2.0 is there."
    }
    function openNewer() {}
    function text(licence: int): string { return "Text of " + licences[licence] }
    function openSource() {}
}
