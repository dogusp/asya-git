pragma Singleton

import QtQuick

// Stands in for the bridge's AtService.
QtObject {
    property string name: "GitHub"
    property string pullWord: "pull request"
    property string pull: ""
    property string into: "main"

    signal shownChanged()

    // Of the stand-in only.
    function reset() {
        name = "GitHub"
        pull = ""
    }
}
