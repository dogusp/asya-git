pragma ComponentBehavior: Bound

import QtQuick
import AsyaForGit

// Beside the list of changes: the diff of the selected file, how many are selected, what is put aside, or what can be done when nothing changed.
FocusScope {
    id: page

    property int corner: 0
    // It is asked for from the start: the menu names its command after the pull request that is there.
    readonly property string pull: AtService.pull
    readonly property string shows: Stashed.shown ? "stash" : !ChangeList.ready ? "waiting" : ChangeList.clean ? "nothing" : ChangeList.selected === 1 ? "diff" : "several"

    Loader {
        anchors.fill: parent
        active: page.shows === "stash"
        focus: active
        sourceComponent: StashPage { corner: page.corner }
    }
    Loader {
        anchors.fill: parent
        active: page.shows === "nothing"
        focus: active
        sourceComponent: NothingToCommit {}
    }
    // It stays while other things are shown: making it for every change of the choice would be seen.
    DiffView {
        objectName: "changesDiff"
        anchors.fill: parent
        visible: page.shows === "diff"
        focus: visible
        spot: "changes"
        corner: page.corner
    }
    Spinner {
        anchors.centerIn: parent
        visible: page.shows === "waiting"
        text: "Looking for changes…"
    }
    Label {
        objectName: "changesWords"
        anchors.centerIn: parent
        visible: page.shows === "several"
        tone: Label.Muted
        text: ChangeList.selected === 0 ? "No file is selected" : ChangeList.selected + " files selected"
    }
}
