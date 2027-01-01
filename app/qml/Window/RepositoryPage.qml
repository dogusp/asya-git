import QtQuick
import AsyaForGit

// What stands beside the sidebar of an open repository, for the tab that is shown there.
FocusScope {
    id: page

    property string tab: "changes"
    property int corner: 0
    // What goes with History's pane.
    property Component history: null

    ChangesPage {
        objectName: "changesPage"
        anchors.fill: parent
        visible: page.tab === "changes"
        focus: visible
        corner: page.corner
    }
    Loader {
        property bool wanted: page.tab === "history"

        objectName: "historyPage"
        anchors.fill: parent
        visible: wanted
        focus: wanted
        active: false
        sourceComponent: page.history
        onWantedChanged: if (wanted) active = true
        Component.onCompleted: if (wanted) active = true
    }
}
