pragma ComponentBehavior: Bound

import QtQuick
import AsyaForGit

// What file it is, what became of it, and how the diff is shown.
Rectangle {
    id: header

    property string folder
    property string name
    property string change
    property bool sideBySide: false
    property bool hideWhitespace: false
    property bool wraps: true
    property bool whole: false
    property bool expandable: false
    readonly property alias button: options

    signal sideBySideAsked(bool on)
    signal whitespaceAsked(bool shown)
    signal wrapAsked(bool on)
    signal wholeAsked(bool on)
    signal searchAsked()

    implicitHeight: Theme.diffHeader
    color: Theme.window

    Row {
        anchors { left: parent.left; leftMargin: Theme.space12; right: options.left; rightMargin: Theme.space8; verticalCenter: parent.verticalCenter }
        spacing: Theme.space8

        StateMark {
            id: mark

            anchors.verticalCenter: parent.verticalCenter
            change: header.change
        }
        Row {
            id: path

            readonly property real room: parent.width - mark.width - parent.spacing

            anchors.verticalCenter: parent.verticalCenter

            // The name is never cut before the folder is gone.
            Label {
                objectName: "diffFolder"
                width: Math.max(0, Math.min(Math.ceil(implicitWidth), path.room - file.width))
                textStyle: Label.Md
                tone: Label.Muted
                text: header.folder.length > 0 ? header.folder + "/" : ""
                elide: Text.ElideLeft
                Accessible.ignored: true
            }
            Label {
                id: file

                objectName: "diffName"
                width: Math.max(0, Math.min(Math.ceil(implicitWidth), path.room))
                textStyle: Label.Md
                weight: Theme.weightSemiBold
                text: header.name
                elide: Text.ElideMiddle
                Accessible.name: header.folder.length > 0 ? header.folder + "/" + header.name : header.name
            }
        }
    }
    IconButton {
        id: options

        objectName: "diffOptions"
        anchors { right: parent.right; rightMargin: Theme.space8; verticalCenter: parent.verticalCenter }
        glyph: "options"
        text: "How the diff is shown"
        active: (loader.item as Menu)?.visible ?? false
        onClicked: {
            const byKey = visualFocus
            loader.active = true
            const menu = loader.item as Menu
            menu.openAt(options, width - menu.width, height, byKey)
        }
    }
    Loader {
        id: loader

        active: false
        sourceComponent: Menu {
            title: "How the diff is shown"

            MenuItem {
                objectName: "sideBySide"
                text: "Side by side"
                markable: true
                marked: header.sideBySide
                onTriggered: header.sideBySideAsked(!header.sideBySide)
            }
            MenuItem {
                objectName: "hideWhitespace"
                text: "Hide whitespace changes"
                markable: true
                marked: header.hideWhitespace
                onTriggered: header.whitespaceAsked(header.hideWhitespace)
            }
            MenuItem {
                objectName: "wrapLines"
                text: "Wrap long lines"
                markable: true
                marked: header.wraps
                onTriggered: header.wrapAsked(!header.wraps)
            }
            MenuItem {
                objectName: "wholeFile"
                text: "Whole file"
                markable: true
                marked: header.whole
                enabled: header.expandable
                reason: "There is nothing more to show"
                onTriggered: header.wholeAsked(!header.whole)
            }
            MenuSeparator {}
            MenuItem {
                text: "Find in this diff…"
                keys: "Ctrl+F"
                onTriggered: header.searchAsked()
            }
        }
    }
    Rectangle {
        anchors { left: parent.left; right: parent.right; bottom: parent.bottom }
        height: Theme.borderWidth
        color: Theme.border
    }
}
