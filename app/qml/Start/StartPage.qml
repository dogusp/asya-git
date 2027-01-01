import QtQuick
import QtQuick.Templates as T
import AsyaForGit

// The ground of a page that fills the window: a title, what it is about, and the page itself, in the middle and never wider than is good to read.
// With large text or in a small window it scrolls.
FocusScope {
    id: page

    required property string title
    property string text
    default property alias content: inside.data

    Flickable {
        id: flick

        // What has the keyboard stays in sight.
        function showFocus() {
            const item = Window.activeFocusItem
            let around = item
            while (around && around !== column)
                around = around.parent
            if (!around || contentHeight <= height)
                return
            const top = item.mapToItem(flick.contentItem, 0, 0).y
            if (top < contentY + Theme.space24)
                contentY = Math.max(0, top - Theme.space24)
            else if (top + item.height > contentY + height - Theme.space24)
                contentY = Math.min(contentHeight - height, top + item.height + Theme.space24 - height)
        }

        anchors.fill: parent
        contentWidth: width
        contentHeight: Math.max(height, column.implicitHeight + 2 * Theme.space40)
        boundsBehavior: Flickable.StopAtBounds
        acceptedButtons: Qt.NoButton
        clip: true

        T.ScrollBar.vertical: ScrollBar {}

        Column {
            id: column

            anchors.centerIn: parent
            width: Math.min(Theme.dialogNarrow, flick.width - 2 * Theme.space24)
            spacing: Theme.space24

            Column {
                width: parent.width
                spacing: Theme.space8

                Label {
                    objectName: "pageTitle"
                    width: parent.width
                    textStyle: Label.Display
                    text: page.title
                    wrapMode: Text.Wrap
                    Accessible.role: Accessible.Heading
                }
                Label {
                    width: parent.width
                    visible: text.length > 0
                    tone: Label.Soft
                    text: page.text
                    wrapMode: Text.Wrap
                }
            }
            Column {
                id: inside

                width: parent.width
                spacing: Theme.space14
            }
        }
        Connections {
            target: flick.Window.window

            function onActiveFocusItemChanged() {
                flick.showFocus()
            }
        }
    }
}
