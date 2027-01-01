pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Templates as T
import AsyaForGit

// A window of settings: the pages on the left, the one that is open on the right. `pages` is a list of { key, text, page }, where `page` is a
// Component; `start` is the key of the first one that is shown. What is changed counts at once, so there is nothing to confirm.
Dialog {
    id: frame

    required property var pages
    property string start

    function openPage(key: string) {
        const index = pages.findIndex(page => page.key === key)
        names.currentIndex = Math.max(0, index)
    }

    bare: true
    preferredWidth: Theme.dialogSettings
    initialFocusItem: names.view
    Component.onCompleted: openPage(start)
    // A field keeps what was typed when the keyboard leaves it, so it leaves before all of this goes.
    onAboutToHide: names.view.forceActiveFocus(Qt.OtherFocusReason)

    Item {
        width: parent.width
        height: Theme.settingsHeight

        ListPane {
            id: names

            objectName: "settingsPages"
            width: Theme.settingWidth
            height: parent.height
            name: "Pages"
            model: frame.pages

            delegate: ListRow {
                id: row

                required property var modelData

                spoken: modelData.text

                Label {
                    width: parent.width
                    anchors.verticalCenter: parent.verticalCenter
                    text: row.modelData.text
                    color: row.ink
                    elide: Text.ElideRight
                }
            }
        }
        Rectangle {
            x: names.width
            width: Theme.borderWidth
            height: parent.height
            color: Theme.border
        }
        Flickable {
            id: flick

            // What has the keyboard stays in sight.
            function showFocus() {
                const item = Window.activeFocusItem
                let inside = item
                while (inside && inside !== holder)
                    inside = inside.parent
                if (!inside || contentHeight <= height)
                    return
                const top = item.mapToItem(contentItem, 0, 0).y
                const highest = Math.max(0, Math.min(contentHeight - height, top - Theme.space20))
                const lowest = Math.max(0, Math.min(contentHeight - height, top + item.height + Theme.space20 - height))
                contentY = Math.max(lowest, Math.min(highest, contentY))
            }

            anchors { left: names.right; leftMargin: Theme.borderWidth; right: parent.right; top: parent.top; bottom: parent.bottom }
            contentWidth: width
            contentHeight: holder.height + 2 * Theme.space18
            boundsBehavior: Flickable.StopAtBounds
            acceptedButtons: Qt.NoButton
            clip: true

            T.ScrollBar.vertical: ScrollBar {}

            Column {
                id: holder

                x: Theme.space20
                y: Theme.space18
                width: flick.width - 2 * Theme.space20
                spacing: Theme.space12

                Label {
                    objectName: "settingsPageTitle"
                    width: parent.width
                    textStyle: Label.Xl
                    text: frame.pages[names.currentIndex]?.text ?? ""
                    Accessible.role: Accessible.Heading
                }
                Loader {
                    objectName: "settingsPage"
                    width: parent.width
                    sourceComponent: frame.pages[names.currentIndex]?.page ?? null
                    onLoaded: flick.contentY = 0
                }
            }
            Connections {
                target: flick.Window.window

                function onActiveFocusItemChanged() {
                    if (frame.visible)
                        flick.showFocus()
                }
            }
        }
    }
}
