import QtQuick
import AsyaForGit

// A field for something that is stored: it shows `stored`, and news of that, until the user types. From then on what was typed stays until it is stored
// itself, or until `showStored` gives it up.
TextField {
    id: field

    property string stored
    property bool touched: false

    function showStored() {
        touched = false
        text = stored
    }

    onEdited: touched = true
    onStoredChanged: if (!touched || text.trim() === stored) showStored()
    Component.onCompleted: if (!touched) text = stored
}
