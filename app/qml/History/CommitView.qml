pragma ComponentBehavior: Bound

import QtQuick
import AsyaForGit

// The commit that is chosen in the history: its message, who made it, its files, and the diff of the one that is current.
FocusScope {
    id: commitView

    // The round corners of the window.
    property int corner: 0
    readonly property alias model: details
    readonly property alias list: fileList
    readonly property bool empty: details.state === "nothing" || details.state === "apart"

    function shownTime(): string {
        return new Date(details.time).toLocaleString(Qt.locale(), Locale.LongFormat)
    }

    CommitDetails {
        id: details

        onCurrentChanged: if (current >= 0) fileList.currentIndex = current
        onCommitIdChanged: words.contentY = 0
    }

    // Long messages are read by scrolling, so that the files always have room.
    Flickable {
        id: words

        objectName: "commitHead"
        anchors { left: parent.left; right: parent.right; top: parent.top }
        height: commitView.empty ? 0 : Math.min(contentHeight, Math.round(commitView.height * 0.4))
        visible: !commitView.empty
        contentHeight: head.implicitHeight + 2 * Theme.space16
        clip: true
        boundsBehavior: Flickable.StopAtBounds
        activeFocusOnTab: contentHeight > height
        Keys.onUpPressed: contentY = Math.max(0, contentY - Theme.textBaseLine)
        Keys.onDownPressed: contentY = Math.min(contentHeight - height, contentY + Theme.textBaseLine)
        Accessible.role: Accessible.Pane
        Accessible.name: "The commit's message"

        Column {
            id: head

            x: Theme.space20
            y: Theme.space16
            width: words.width - 2 * x
            spacing: Theme.space8

            Label {
                objectName: "commitTitle"
                width: parent.width
                textStyle: Label.Title
                text: details.summary
                wrapMode: Text.Wrap
                Accessible.role: Accessible.Heading
            }
            TextEdit {
                objectName: "commitBody"
                width: parent.width
                visible: text.length > 0
                text: details.state === "one" ? details.body : ""
                textFormat: TextEdit.PlainText
                readOnly: true
                selectByMouse: true
                activeFocusOnTab: true
                wrapMode: TextEdit.Wrap
                font.family: Theme.fontFamily
                font.pixelSize: Theme.textBase
                color: Theme.textSoft
                selectionColor: Theme.selection
                selectedTextColor: Theme.selectionText
                Accessible.role: Accessible.EditableText
                Accessible.name: "Description"
                Accessible.readOnly: true
            }
            Flow {
                width: parent.width
                visible: details.state === "one"
                spacing: Theme.space12

                Row {
                    spacing: Theme.space6

                    Avatar {
                        id: avatar

                        size: Theme.avatarSmall
                        person: details.person
                        picture: details.picture
                    }
                    Label {
                        objectName: "commitAuthor"
                        anchors.verticalCenter: parent.verticalCenter
                        textStyle: Label.Md
                        weight: Theme.weightSemiBold
                        text: details.person
                        elide: Text.ElideRight
                        width: Math.min(implicitWidth, head.width - avatar.width - Theme.space6)
                    }
                }
                Label { textStyle: Label.Md; tone: Label.Muted; text: details.email; width: Math.min(implicitWidth, head.width); elide: Text.ElideMiddle }
                Label { textStyle: Label.Md; tone: Label.Muted; text: commitView.shownTime() + " (" + details.when + ")" }
                LinkButton {
                    objectName: "commitId"
                    small: true
                    implicitHeight: Theme.textMdLine
                    font.family: Theme.monoFontFamily
                    text: details.shortId
                    Accessible.name: "Copy the id " + details.shortId
                    onClicked: {
                        Shell.copy(details.commitId)
                        Accessible.announce("Copied")
                    }
                }
                Repeater {
                    model: details.tags

                    Pill {
                        required property string modelData

                        text: modelData
                        spoken: "Tag " + modelData
                    }
                }
            }
            Label {
                objectName: "commitOthers"
                width: parent.width
                visible: details.state === "one" && text.length > 0
                textStyle: Label.Md
                tone: Label.Muted
                wrapMode: Text.Wrap
                text: [details.coAuthors.length > 0 ? "With " + details.coAuthors : "", details.committer.length > 0 ? "Put into the history by " + details.committer : ""].filter(part => part.length > 0).join(". ")
            }
            Row {
                visible: details.signature.length > 0
                spacing: Theme.space6

                Icon {
                    anchors.verticalCenter: parent.verticalCenter
                    glyph: details.signatureWarns ? "warning" : "lock"
                    color: details.signatureWarns ? Theme.warning : Theme.muted
                }
                Label { objectName: "commitSignature"; textStyle: Label.Md; tone: Label.Muted; text: details.signature }
            }
            Row {
                visible: details.files >= 0
                spacing: Theme.space12

                Label { objectName: "commitFiles"; textStyle: Label.Md; text: details.files === 1 ? "1 changed file" : details.files + " changed files" }
                // The sign tells them apart, not the colour alone.
                Label { objectName: "commitAdded"; textStyle: Label.Md; tone: Label.Positive; text: "+" + details.added; Accessible.name: details.added + " lines added" }
                Label { textStyle: Label.Md; tone: Label.Negative; text: "\u2212" + details.removed; Accessible.name: details.removed + " lines deleted" }
            }
            Note {
                objectName: "commitProblem"
                width: parent.width
                visible: details.state === "failed"
                kind: Note.Problem
                title: "The files of this commit could not be read"
                text: details.text
            }
        }
    }
    Rectangle {
        id: line

        anchors { left: parent.left; right: parent.right; top: words.bottom }
        height: Theme.borderWidth
        visible: !commitView.empty
        color: Theme.border
    }

    ListPane {
        id: fileList

        objectName: "commitFileList"
        anchors { left: parent.left; top: line.bottom; bottom: parent.bottom; bottomMargin: commitView.corner }
        width: WindowFrame.commitFilesWidth
        visible: !commitView.empty
        name: "Changed files"
        model: details
        emptyText: details.files === 0 ? "No file is another" : ""
        onChosen: (index) => details.choose(index)

        delegate: ListRow {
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
    }
    DiffView {
        id: diff

        objectName: "commitDiff"
        anchors { left: fileList.right; leftMargin: Theme.borderWidth; right: parent.right; top: line.bottom; bottom: parent.bottom }
        visible: !commitView.empty && details.current >= 0
        spot: "history"
        corner: commitView.corner
    }
    SplitHandle {
        objectName: "commitFilesEdge"
        x: fileList.width - width / 2
        anchors { top: line.bottom; bottom: parent.bottom }
        visible: !commitView.empty
        name: "Width of the list of files"
        size: WindowFrame.commitFilesWidth
        minimum: Theme.sidebarMin
        maximum: Math.max(minimum, Math.min(Theme.sidebarMax, commitView.width / 2))
        initial: Theme.fileListWidth
        onAsked: (size) => WindowFrame.setPane("commitFiles", size)
    }

    Column {
        anchors.centerIn: parent
        width: Math.min(parent.width - 2 * Theme.space24, Theme.dialogNarrow)
        visible: commitView.empty
        spacing: Theme.space8

        Label {
            objectName: "commitNothing"
            width: parent.width
            textStyle: Label.TitleLg
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.Wrap
            text: details.state === "apart" ? details.summary : "No commit is chosen"
        }
        Label {
            width: parent.width
            tone: Label.Muted
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.Wrap
            text: details.state === "apart" ? details.text : "Choose one in the history to see what it changed."
        }
    }
}
