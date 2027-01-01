import QtQuick

// Stands in for the bridge's CodeLine, which lays the text out: here every letter is eight wide, and nothing wraps.
Item {
    property string text: ""
    property var runs: undefined
    property string colours: ""
    property string family: ""
    property int pixels: 0
    property real lineHeight: 0
    property real room: 0
    property bool wraps: false
    property real offset: 0
    property int from: 0
    property int to: 0

    function positionAt(x: real, y: real): int { return Math.max(0, Math.min(text.length, Math.round((x + (wraps ? 0 : offset)) / 8))) }

    // Of the stand-in only.
    implicitHeight: lineHeight
}
