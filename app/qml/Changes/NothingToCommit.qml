import QtQuick
import QtQuick.Templates as T
import AsyaForGit

// Nothing has changed: what can be done next, the most useful first. What the remote wants comes from the same place as the toolbar's button.
FocusScope {
    id: page

    readonly property string remote: RemoteButton.kind
    // "Fetch" is no step that anything waits for.
    readonly property bool remoteWaits: remote.length > 0 && remote !== "fetch"
    readonly property var remoteWords: ({
        "pull": ["Get the new commits", "Others have pushed to this branch. Pulling brings their commits here."],
        "push": ["Send your commits", "They are only on this computer so far."],
        "push-tags": ["Send your new tags", "They are only on this computer so far."],
        "force-push": ["Replace the branch at the remote", "Your commits were made anew here, and the remote still has the old ones."],
        "publish-branch": ["Publish this branch", "The remote does not have it yet. Publishing lets others see it, and a pull request needs it."],
        "publish-repository": ["Publish this repository", "It is only on this computer. Publishing puts it at a service, as a copy and to share it."]
    })

    component Step: NextStep {
        required property string command
        readonly property var entry: Commands.entries[command]

        width: parent?.width ?? 0
        keys: entry.keys
        usable: entry.usable
        reason: entry.reason
        onChosen: Commands.run(command)
    }

    Flickable {
        id: flick

        anchors.fill: parent
        contentHeight: column.height + 2 * Theme.space40
        boundsBehavior: Flickable.StopAtBounds
        acceptedButtons: Qt.NoButton
        clip: contentHeight > height

        T.ScrollBar.vertical: ScrollBar {}

        Column {
            id: column

            x: Math.round((flick.width - width) / 2)
            y: Theme.space40
            width: Math.min(Theme.dialogWide, flick.width - 2 * Theme.space24)
            spacing: Theme.space12

            Label {
                objectName: "nothingTitle"
                width: parent.width
                textStyle: Label.TitleLg
                text: "No local changes"
                Accessible.role: Accessible.Heading
            }
            Label {
                width: parent.width
                bottomPadding: Theme.space8
                tone: Label.Soft
                wrapMode: Text.Wrap
                text: "Everything is committed. This is what you can do next."
            }
            NextStep {
                objectName: "stepRemote"
                width: parent.width
                visible: page.remoteWaits
                wanted: true
                title: page.remoteWords[page.remote]?.[0] ?? ""
                text: page.remoteWords[page.remote]?.[1] ?? ""
                action: RemoteButton.action
                usable: RemoteButton.usable
                reason: RemoteButton.below
                onChosen: RemoteButton.press()
            }
            NextStep {
                objectName: "stepStash"
                width: parent.width
                visible: Stashed.there
                wanted: !page.remoteWaits
                title: "Look at the stashed changes"
                text: Stashed.words
                action: "Show them"
                keys: Commands.entries["stashed-changes"].keys
                onChosen: Stashed.show(true)
            }
            Step {
                id: pull

                objectName: "stepPull"
                command: "pull-request"
                visible: entry.usable
                wanted: !page.remoteWaits && !Stashed.there
                title: AtService.pull.length > 0 ? "See how your " + AtService.pullWord + " stands" : "Begin a " + AtService.pullWord
                text: AtService.pull.length > 0 ? AtService.pull : "Others can look at your commits before they go into " + (AtService.into.length > 0 ? AtService.into : "the default branch") + "."
                action: AtService.pull.length > 0 ? "Open it" : "Begin it"
            }
            Step {
                objectName: "stepEditor"
                command: "open-editor"
                wanted: !page.remoteWaits && !Stashed.there && !pull.visible
                title: "Work on the files"
                text: "What you change shows up here by itself."
                action: "Open the editor"
            }
            Step {
                objectName: "stepFolder"
                command: "show-in-folder"
                title: "Look at the files"
                text: Repository.folder
                action: "Show the folder"
            }
            Step {
                objectName: "stepService"
                command: "view-at-service"
                visible: entry.usable
                title: "See it at " + AtService.name
                text: "The page of this repository opens in your browser."
                action: "Open the page"
            }
        }
    }
}
