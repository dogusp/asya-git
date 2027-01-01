pragma Singleton

import QtQuick

// Stands in for the bridge's Session, which decides the modes Theme draws in. It has exactly the members of the real object, only
// that a test may write them, and `reset`.
QtObject {
    id: session

    // The choice of the settings, or the system's when they say so.
    property bool dark: false
    property bool highContrast: false
    property bool reduceMotion: false
    // From 0.9 to 2.0; the core keeps it in there.
    property real textScale: 1.0
    // "linux", "windows" or "macos".
    property string system: "linux"
    property string trash: "trash"

    // The eight colours that follow the accent, for the light or dark in force. These are Blue's.
    property color accent: dark ? "#47b0ff" : "#0062b8"
    property color accentHover: dark ? "#75c4ff" : "#004c90"
    property color accentFill: dark ? "#0161ae" : "#036ac9"
    property color accentFillHover: dark ? "#136cb4" : "#1574cd"
    property color accentFillPress: dark ? "#01569b" : "#035eb3"
    property color accentOn: dark ? "#ffffff" : "#ffffff"
    property color controlOn: dark ? "#0091ff" : "#036ac9"
    property color selection: dark ? "#2a4a62" : "#d1e3f2"

    // A contrast theme of Windows and its system colours. False everywhere else.
    property bool contrastTheme: false
    property color contrastWindow: "#202020"
    property color contrastWindowText: "#ffffff"
    property color contrastHighlight: "#8ee3f0"
    property color contrastHighlightText: "#263b50"
    property color contrastHotlight: "#75e9fc"
    property color contrastGrayText: "#a6a6a6"

    // Of the stand-in only: back to how a test begins.
    function reset() {
        dark = false
        highContrast = false
        reduceMotion = false
        contrastTheme = false
        textScale = 1.0
        system = "linux"
    }
}
