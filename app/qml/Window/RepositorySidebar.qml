import QtQuick
import AsyaForGit

// The sidebar of an open repository: the tabs "Changes" and "History". Which one is shown is kept by the window, whose content goes with it.
// Both panes stay once they were made, so that nothing typed or chosen is lost by looking at the other.
FocusScope {
    id: sidebar

    property string tab: "changes"
    // History's pane; without it there is no tab for it.
    property Component history: null

    signal asked(string tab)

    Tabs {
        id: tabs

        objectName: "sidebarTabs"
        anchors { left: parent.left; right: parent.right; top: parent.top }
        name: "Changes and history"
        tabs: sidebar.history ? [{ text: "Changes", count: changeCount }, { text: "History" }] : [{ text: "Changes", count: changeCount }]
        currentIndex: sidebar.tab === "history" ? 1 : 0
        onAsked: (index) => sidebar.asked(index === 1 ? "history" : "changes")

        readonly property int changeCount: ChangeList.total
    }
    ChangesPane {
        objectName: "changesPane"
        anchors { left: parent.left; right: parent.right; top: tabs.bottom; bottom: parent.bottom }
        visible: sidebar.tab === "changes"
        focus: visible
    }
    Loader {
        id: past

        property bool wanted: sidebar.tab === "history"

        objectName: "historyPlace"
        anchors { left: parent.left; right: parent.right; top: tabs.bottom; bottom: parent.bottom }
        visible: wanted
        focus: wanted
        active: false
        sourceComponent: sidebar.history
        onWantedChanged: if (wanted) active = true
        Component.onCompleted: if (wanted) active = true
    }
}
