import QtQuick

// Stands in for the bridge's AboutApp.
QtObject {
    property string version: "1.0.0"
    property list<string> licences: ["One", "Two"]

    function text(licence: int): string { return "Text of " + licences[licence] }
    function openSource() {}
}
