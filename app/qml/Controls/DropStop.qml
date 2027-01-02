import QtQuick

// Lies in the scrim under a foldout or a dialog: commits that are let go there fall on nothing. Without it the list that is covered would take them.
DropArea {
    objectName: "dropStop"
    anchors.fill: parent
    keys: ["commits"]
    onDropped: (drop) => drop.accept()
}
