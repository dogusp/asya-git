import QtQuick
import AsyaForGit

// A changed file: its check box, its path with the folder muted, and what happened to it.
ListRow {
    id: row

    required property string folder
    required property string name
    required property string before
    required property string change
    required property string submodule
    required property int tick
    required property bool selected

    signal includeAsked(int index, bool on)

    implicitHeight: Theme.rowFile
    chosen: selected

    CheckBox {
        id: box

        objectName: "changeBox"
        anchors { left: parent.left; leftMargin: -Theme.space8; verticalCenter: parent.verticalCenter }
        inRow: true
        onAccent: row.onAccent
        checkState: row.tick
        spoken: "Include " + row.folder + row.name
        onAsked: (on) => row.includeAsked(row.index, on)
    }
    // The name is what tells files apart, so the folder is cut short first.
    Label {
        id: folderWords

        anchors { left: box.right; leftMargin: Theme.space4; verticalCenter: parent.verticalCenter }
        width: Math.min(implicitWidth, Math.max(0, mark.x - Theme.space8 - x - nameWords.implicitWidth))
        text: row.folder
        textStyle: Label.Md
        color: row.inkSoft
        elide: Text.ElideLeft
    }
    Label {
        id: nameWords

        objectName: "changeName"
        anchors { left: folderWords.right; verticalCenter: parent.verticalCenter }
        width: Math.min(implicitWidth, Math.max(0, mark.x - Theme.space8 - x))
        text: row.name
        textStyle: Label.Md
        color: row.ink
        elide: Text.ElideMiddle
    }
    StateMark {
        id: mark

        anchors { right: parent.right; verticalCenter: parent.verticalCenter }
        change: row.change
        onAccent: row.onAccent
    }
    ToolTip {
        text: row.folder + row.name + (row.before.length > 0 ? "\nBefore: " + row.before : "") + (row.submodule.length > 0 ? "\n" + row.submodule : "")
        wanted: row.hovered && (folderWords.truncated || nameWords.truncated || row.before.length > 0 || row.submodule.length > 0)
    }
}
