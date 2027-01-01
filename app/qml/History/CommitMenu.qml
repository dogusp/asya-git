pragma ComponentBehavior: Bound

import QtQuick
import QtQml.Models
import AsyaForGit

// What can be done with the commits that are chosen, or with the one under the pointer.
Menu {
    id: commitMenu

    required property CommitList history
    required property ListPane pane

    // Of the row it was opened on, which can move or go while it is open.
    property string commit
    property list<string> tags: []
    readonly property int many: history.chosenCount

    function act(what: string) {
        history.act(what, commit)
    }

    title: many > 1 ? many + " commits" : "Commit"
    onAboutToShow: {
        const index = pane.menuIndex
        const row = (index === pane.currentIndex ? pane.view.currentItem : pane.view.itemAtIndex(index)) as CommitRow
        commit = row?.commitId ?? ""
        tags = row?.tagNames ?? []
    }

    MenuItem { text: commitMenu.many > 1 ? "Revert these commits" : "Revert this commit"; onTriggered: commitMenu.act("revert") }
    MenuItem {
        // Out of another branch: those of this one are here already.
        visible: commitMenu.history.comparing && commitMenu.history.side === 0
        text: commitMenu.many > 1 ? "Copy these commits to" : "Copy this commit to"
        subject: commitMenu.history.here
        onTriggered: commitMenu.act("copy-here")
    }
    MenuSeparator {}
    MenuItem { text: "Check out this commit"; enabled: commitMenu.many < 2; reason: "Only one can be checked out"; onTriggered: commitMenu.act("check-out") }
    MenuItem { text: "Create a tag…"; enabled: commitMenu.many < 2; reason: "A tag stands at one commit"; onTriggered: commitMenu.act("tag") }
    Instantiator {
        model: commitMenu.many < 2 ? commitMenu.tags : []
        delegate: MenuItem {
            required property string modelData

            text: "Delete the tag"
            subject: modelData
            danger: true
            onTriggered: commitMenu.history.deleteTag(modelData)
        }
        // After what stands above, before the line.
        onObjectAdded: (index, object) => commitMenu.insertItem(5 + index, object)
        onObjectRemoved: (index, object) => commitMenu.removeItem(object)
    }
    MenuSeparator {}
    MenuItem { text: commitMenu.many > 1 ? "Copy the ids" : "Copy the id"; onTriggered: commitMenu.act("copy-id") }
    MenuItem { text: commitMenu.tags.length > 1 ? "Copy the tags" : "Copy the tag"; visible: commitMenu.tags.length > 0 && commitMenu.many < 2; onTriggered: Shell.copy(commitMenu.tags.join("\n")) }
    MenuItem { text: "View at the service"; enabled: commitMenu.many < 2; reason: "Choose one commit"; onTriggered: commitMenu.act("at-service") }
}
