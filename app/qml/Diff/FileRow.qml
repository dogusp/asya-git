import QtQuick
import AsyaForGit

// A changed file in a list beside its diff: of a commit, and of a pull request before it is begun.
ListRow {
    id: file

    required property string folder
    required property string name
    required property string change

    implicitHeight: Theme.rowFile

    // The name is what tells files apart, so the folder is cut short first.
    Label {
        id: folderWords

        anchors { left: parent.left; verticalCenter: parent.verticalCenter }
        width: Math.min(implicitWidth, Math.max(0, mark.x - Theme.space8 - nameWords.implicitWidth))
        textStyle: Label.Md
        text: file.folder
        color: file.inkSoft
        elide: Text.ElideLeft
    }
    Label {
        id: nameWords

        objectName: "fileName"
        anchors { left: folderWords.right; verticalCenter: parent.verticalCenter }
        width: Math.min(implicitWidth, Math.max(0, mark.x - Theme.space8 - x))
        textStyle: Label.Md
        text: file.name
        color: file.ink
        elide: Text.ElideMiddle
    }
    StateMark {
        id: mark

        anchors { right: parent.right; verticalCenter: parent.verticalCenter }
        change: file.change
        onAccent: file.onAccent
    }
}
