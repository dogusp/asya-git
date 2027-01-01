pragma ComponentBehavior: Bound

import QtQuick
import AsyaForGit

// All keys that do something, under the menus their commands are in. It is made from the commands, so it can't say anything else than they do.
Dialog {
    id: dialog

    title: "Keyboard shortcuts"
    preferredWidth: Theme.dialogWide
    defaultButton: leave
    initialFocusItem: pane.view

    Label {
        objectName: "shortcutsMore"
        width: parent.width
        visible: Session.system !== "macos"
        textStyle: Label.Md
        tone: Label.Soft
        text: "F10 goes to the menus and back. Shift+F10 opens the menu of what is chosen."
        wrapMode: Text.Wrap
    }
    ListPane {
        id: pane

        objectName: "shortcutsList"
        width: parent.width
        height: Theme.shortcutsHeight
        name: "Keyboard shortcuts"
        model: ShortcutList {}
        groupRole: "menu"
        currentIndex: 0

        delegate: ListRow {
            id: row

            required property string title
            required property string keys
            required property string also

            // "Delete…" is an entry that asks; here it only names what the keys do.
            readonly property string words: title.endsWith("…") ? title.slice(0, -1) : title

            spoken: [words, Theme.shownKeys(keys), Theme.shownKeys(also)].filter(part => part.length > 0).join(", ")

            Label {
                objectName: "shortcutTitle"
                anchors { left: parent.left; right: shown.left; rightMargin: Theme.space12; verticalCenter: parent.verticalCenter }
                text: row.words
                color: row.ink
                elide: Text.ElideRight
            }
            Row {
                id: shown

                anchors { right: parent.right; verticalCenter: parent.verticalCenter }
                spacing: Theme.space6

                Label { objectName: "shortcutKeys"; textStyle: Label.Md; text: Theme.shownKeys(row.keys); color: row.ink }
                Label { visible: row.also.length > 0; textStyle: Label.Md; text: "or"; color: row.inkSoft }
                Label { visible: row.also.length > 0; textStyle: Label.Md; text: Theme.shownKeys(row.also); color: row.ink }
            }
        }
    }

    buttons: [
        Button { id: leave; objectName: "shortcutsClose"; kind: Button.Primary; text: "Close"; onClicked: dialog.close() }
    ]
}
