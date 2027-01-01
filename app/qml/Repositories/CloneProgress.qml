import QtQuick
import AsyaForGit

// How far a clone is: the bar, and what happens at the moment.
Column {
    id: progress

    required property Cloner cloner

    visible: cloner.busy
    spacing: Theme.space8

    ProgressBar {
        objectName: "cloneProgress"
        width: parent.width
        name: "Cloning"
        value: progress.cloner.part
    }
    Label {
        objectName: "cloneWords"
        width: parent.width
        tone: Label.Soft
        text: progress.cloner.stopping ? "Stopping…" : progress.cloner.words
        wrapMode: Text.Wrap
    }
}
