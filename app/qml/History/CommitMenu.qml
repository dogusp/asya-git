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
    // It is the one that the branch stands at.
    property bool newest: false
    // Others can have it.
    property bool pushed: false
    readonly property bool changeable: !history.comparing && history.whyNotRewrite.length === 0
    readonly property string whyNot: history.comparing ? "Stop comparing first" : history.whyNotRewrite.length > 0 ? history.whyNotRewrite : "Empty the search first"
    readonly property bool resettable: !history.comparing && history.whyNotReset.length === 0
    readonly property int many: history.chosenCount
    // The page of the repository can be opened, so that of a commit can too.
    readonly property var service: Commands.entries["view-at-service"]

    function placeOf(item: Item): int {
        for (let index = 0; index < count; ++index) {
            if (itemAt(index) === item)
                return index
        }
        return count
    }
    function act(what: string) {
        history.act(what, commit)
    }

    title: many > 1 ? many + " commits" : "Commit"
    onAboutToShow: {
        const index = pane.menuIndex
        const row = (index === pane.currentIndex ? pane.view.currentItem : pane.view.itemAtIndex(index)) as CommitRow
        commit = row?.commitId ?? ""
        tags = row?.tagNames ?? []
        pushed = history.hasRemote && !(row?.notPushed ?? false)
        newest = index === 0 && history.rearrangeable && history.chosenCount < 2
    }

    MenuItem {
        objectName: "menuAmend"
        visible: commitMenu.newest
        text: "Amend commit…"
        onTriggered: {
            // It is changed where commits are made.
            Commands.run("changes")
            CommitBox.setOption("amend", true)
        }
    }
    MenuItem {
        objectName: "menuUndo"
        visible: commitMenu.newest
        text: "Undo this commit…"
        enabled: !commitMenu.pushed
        reason: "It is at the remote already. It can be reverted"
        onTriggered: commitMenu.act("undo")
    }
    MenuItem { objectName: "menuReword"; text: "Change the message…"; enabled: commitMenu.changeable && commitMenu.many < 2; reason: commitMenu.changeable ? "Choose one commit" : commitMenu.whyNot; onTriggered: commitMenu.act("reword") }
    MenuItem { text: commitMenu.many > 1 ? "Squash " + commitMenu.many + " commits…" : "Squash…"; enabled: commitMenu.changeable && commitMenu.many > 1; reason: commitMenu.changeable ? "Choose several commits" : commitMenu.whyNot; onTriggered: commitMenu.act("squash") }
    MenuItem { text: "Move up"; keys: "Alt+Up"; enabled: commitMenu.history.rearrangeable; reason: commitMenu.whyNot; onTriggered: commitMenu.history.shift(-1) }
    MenuItem { text: "Move down"; keys: "Alt+Down"; enabled: commitMenu.history.rearrangeable; reason: commitMenu.whyNot; onTriggered: commitMenu.history.shift(1) }
    MenuItem { objectName: "menuReset"; text: "Reset to this commit…"; enabled: commitMenu.resettable && commitMenu.many < 2 && !commitMenu.newest; reason: commitMenu.history.comparing ? commitMenu.whyNot : !commitMenu.resettable ? commitMenu.history.whyNotReset : commitMenu.many > 1 ? "Choose one commit" : "The branch is there already"; onTriggered: commitMenu.act("reset") }
    MenuSeparator {}
    MenuItem { text: commitMenu.many > 1 ? "Revert these commits" : "Revert this commit"; onTriggered: commitMenu.act("revert") }
    MenuItem {
        // Out of another branch: those of this one are here already.
        visible: commitMenu.history.comparing && commitMenu.history.side === 0
        text: "Cherry-pick to"
        subject: commitMenu.history.here
        onTriggered: commitMenu.act("cherry-pick")
    }
    MenuItem { text: "Cherry-pick…"; onTriggered: commitMenu.act("cherry-pick-to") }
    MenuItem { objectName: "menuBranch"; text: "New branch from this commit…"; enabled: commitMenu.many < 2; reason: "A branch begins at one commit"; onTriggered: commitMenu.act("branch") }
    MenuItem { text: "Check out this commit"; enabled: commitMenu.many < 2; reason: "Only one can be checked out"; onTriggered: commitMenu.act("check-out") }
    MenuSeparator {}
    MenuItem { id: tagging; text: "Create a tag…"; enabled: commitMenu.many < 2; reason: "A tag stands at one commit"; onTriggered: commitMenu.act("tag") }
    Instantiator {
        model: commitMenu.many < 2 ? commitMenu.tags : []
        delegate: MenuItem {
            required property string modelData

            objectName: "menuPushTag"
            text: "Push the tag"
            subject: modelData
            enabled: commitMenu.history.hasRemote
            reason: "This repository has no remote"
            onTriggered: commitMenu.history.pushTag(modelData)
        }
        onObjectAdded: (index, object) => commitMenu.insertItem(commitMenu.placeOf(tagging) + 1 + index, object)
        onObjectRemoved: (index, object) => commitMenu.removeItem(object)
    }
    Instantiator {
        model: commitMenu.many < 2 ? commitMenu.tags : []
        delegate: MenuItem {
            required property string modelData

            text: "Delete the tag"
            subject: modelData
            danger: true
            onTriggered: commitMenu.history.deleteTag(modelData)
        }
        // After all those that push one.
        onObjectAdded: (index, object) => commitMenu.insertItem(commitMenu.placeOf(afterTags), object)
        onObjectRemoved: (index, object) => commitMenu.removeItem(object)
    }
    MenuSeparator { id: afterTags }
    MenuItem { text: commitMenu.many > 1 ? "Copy the ids" : "Copy the id"; onTriggered: commitMenu.act("copy-id") }
    MenuItem { text: commitMenu.tags.length > 1 ? "Copy the tags" : "Copy the tag"; visible: commitMenu.tags.length > 0 && commitMenu.many < 2; onTriggered: Shell.copy(commitMenu.tags.join("\n")) }
    MenuItem { objectName: "menuAtService"; text: "View at the service"; enabled: commitMenu.service.usable && commitMenu.many < 2; reason: commitMenu.service.usable ? "Choose one commit" : commitMenu.service.reason; onTriggered: commitMenu.act("at-service") }
}
