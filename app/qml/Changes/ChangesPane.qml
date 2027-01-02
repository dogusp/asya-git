pragma ComponentBehavior: Bound

import QtQuick
import AsyaForGit

// The tab "Changes": the changed files with their filter and check boxes, and under them the box for the next commit. Selecting a file shows its
// diff beside it.
FocusScope {
    id: pane

    readonly property bool clean: ChangeList.ready && ChangeList.clean
    readonly property string whyNotLarge: "Git LFS keeps only files that are there, and no submodules"

    // Nothing is copied over what is there if no path could be: that is told.
    function copyPaths(whole: bool) {
        const lines = ChangeList.paths(whole)
        if (lines.length > 0)
            Shell.copy(lines)
    }
    function focusFilter() {
        search.input.forceActiveFocus(Qt.ShortcutFocusReason)
        search.selectAll()
    }
    function focusSummary() {
        box.focusSummary()
    }
    function applyFilter() {
        ChangeList.filter(search.text, kinds.isNew, kinds.changed, kinds.removed, kinds.chosen)
    }

    QtObject {
        id: kinds

        property bool isNew: false
        property bool changed: false
        property bool removed: false
        property bool chosen: false
        readonly property bool any: isNew || changed || removed || chosen
    }
    Connections {
        target: ChangeList

        // The row of the file whose diff is shown; the keyboard follows when that file moves.
        function onShownChanged() {
            if (ChangeList.current >= 0)
                files.currentIndex = ChangeList.current
        }
    }
    Connections {
        target: Commands

        // After the window went to this tab, if it showed the other one.
        function onAsked(name) {
            if (name === "filter-changes")
                Qt.callLater(pane.focusFilter)
            else if (name === "go-to-summary")
                Qt.callLater(pane.focusSummary)
            else if (name === "stashed-changes")
                Stashed.show(!Stashed.shown)
        }
    }

    SearchField {
        id: search

        objectName: "changeFilter"
        anchors { left: parent.left; leftMargin: Theme.space12; right: options.left; rightMargin: Theme.space4; top: parent.top; topMargin: Theme.space10 }
        placeholder: "Filter changed files"
        list: files
        found: ChangeList.found
        onEdited: pane.applyFilter()
    }
    IconButton {
        id: options

        objectName: "changeKinds"
        anchors { right: parent.right; rightMargin: Theme.space8; verticalCenter: search.verticalCenter }
        glyph: "options"
        text: kinds.any ? "Which files are shown: some" : "Which files are shown: all"
        active: kinds.any
        onClicked: {
            kindMenu.active = true
            const menu = kindMenu.item as Menu
            menu.openAt(options, 0, options.height, visualFocus)
        }
    }
    Loader {
        id: kindMenu

        active: false
        sourceComponent: Menu {
            title: "Which files are shown"

            MenuItem { text: "New files"; markable: true; marked: kinds.isNew; onTriggered: { kinds.isNew = !kinds.isNew; pane.applyFilter() } }
            MenuItem { text: "Changed files"; markable: true; marked: kinds.changed; onTriggered: { kinds.changed = !kinds.changed; pane.applyFilter() } }
            MenuItem { text: "Deleted files"; markable: true; marked: kinds.removed; onTriggered: { kinds.removed = !kinds.removed; pane.applyFilter() } }
            MenuItem { text: "Included files"; markable: true; marked: kinds.chosen; onTriggered: { kinds.chosen = !kinds.chosen; pane.applyFilter() } }
            MenuSeparator {}
            MenuItem {
                text: "All files"
                enabled: kinds.any
                reason: "All are shown already"
                onTriggered: {
                    kinds.isNew = kinds.changed = kinds.removed = kinds.chosen = false
                    pane.applyFilter()
                }
            }
        }
    }
    CheckBox {
        id: all

        objectName: "includeAll"
        anchors { left: parent.left; leftMargin: Theme.space14; top: search.bottom; topMargin: Theme.space4 }
        enabled: ChangeList.ready && !ChangeList.clean
        checkState: ChangeList.tick
        text: "Include all"
        onAsked: (on) => ChangeList.includeAll(on)
    }
    Label {
        objectName: "changeCount"
        anchors { left: all.right; leftMargin: Theme.space8; right: parent.right; rightMargin: Theme.space14; verticalCenter: all.verticalCenter }
        horizontalAlignment: Text.AlignRight
        textStyle: Label.Sm
        tone: Label.Muted
        text: ChangeList.ready ? ChangeList.found : ""
        elide: Text.ElideRight
    }
    Rectangle {
        id: line

        anchors { left: parent.left; right: parent.right; top: all.bottom; topMargin: Theme.space4 }
        height: Theme.borderWidth
        color: Theme.border
    }

    ListPane {
        id: files

        objectName: "changeList"
        anchors { left: parent.left; right: parent.right; top: line.bottom; bottom: aside.top; bottomMargin: aside.visible ? Theme.space8 : 0 }
        focus: true
        name: "Changed files"
        model: ChangeList
        filter: search
        extended: true
        emptyText: !ChangeList.ready ? "Looking for changes…" : ChangeList.clean ? "Nothing has changed" : "No changed file is like this"
        delegate: ChangeRow {
            onIncludeAsked: (index, on) => ChangeList.include(index, on)
        }
        onChosen: (index, choice) => {
            // One of these files is looked at now, and not what is put aside.
            if (Stashed.shown)
                Stashed.show(false)
            ChangeList.choose(index, choice)
        }
        onAllChosen: ChangeList.chooseAll()
        onToggled: (index) => ChangeList.toggle(index)
        onOpened: if (ChangeList.canOpen) ChangeList.openSelected()
        menu: Menu {
            title: "Changed files"
            // It stays about these files while it is open.
            onAboutToShow: ChangeList.menuOpens()

            MenuItem {
                objectName: "menuDiscard"
                text: ChangeList.menuCount > 1 ? "Discard the changes of " + ChangeList.menuCount + " files…" : "Discard changes…"
                danger: true
                enabled: ChangeList.menuCount > 0
                onTriggered: ChangeList.discard()
            }
            MenuSeparator {}
            MenuItem {
                objectName: "menuInclude"
                text: ChangeList.menuCount > 1 ? "Include these files" : "Include this file"
                enabled: ChangeList.menuCount > 0 && ChangeList.menuTick !== CheckBox.On
                reason: ChangeList.menuCount > 1 ? "All of them are included" : "It is included"
                onTriggered: ChangeList.includeThose(true)
            }
            MenuItem {
                objectName: "menuExclude"
                text: ChangeList.menuCount > 1 ? "Leave these files out" : "Leave this file out"
                enabled: ChangeList.menuCount > 0 && ChangeList.menuTick !== CheckBox.Off
                reason: ChangeList.menuCount > 1 ? "None of them is included" : "It is not included"
                onTriggered: ChangeList.includeThose(false)
            }
            MenuSeparator {}
            MenuItem {
                objectName: "menuIgnore"
                text: ChangeList.menuCount > 1 ? "Ignore these files" : "Ignore this file"
                enabled: ChangeList.canIgnore
                reason: "Git knows it already, so ignoring it would change nothing"
                onTriggered: ChangeList.ignore("files")
            }
            MenuItem {
                text: "Ignore the folder"
                subject: ChangeList.folder
                enabled: ChangeList.canIgnore && ChangeList.menuCount === 1 && ChangeList.folder.length > 0
                reason: ChangeList.canIgnore ? "It is in no folder" : "Git knows it already, so ignoring it would change nothing"
                onTriggered: ChangeList.ignore("folder")
            }
            MenuItem {
                text: "Ignore all files with the ending"
                subject: ChangeList.ending.length > 0 ? "." + ChangeList.ending : ""
                enabled: ChangeList.canIgnore && ChangeList.menuCount === 1 && ChangeList.ending.length > 0
                reason: ChangeList.canIgnore ? "Its name has no ending, or one that can't be shown" : "Git knows it already, so ignoring it would change nothing"
                onTriggered: ChangeList.ignore("ending")
            }
            MenuItem {
                objectName: "menuKeepLarge"
                text: ChangeList.menuCount > 1 ? "Keep these files in Git LFS" : "Keep this file in Git LFS"
                enabled: ChangeList.canKeepLarge
                reason: pane.whyNotLarge
                onTriggered: ChangeList.keepLarge("files")
            }
            MenuItem {
                objectName: "menuKeepEnding"
                text: "Keep in Git LFS all files with the ending"
                subject: ChangeList.ending.length > 0 ? "." + ChangeList.ending : ""
                enabled: ChangeList.canKeepLarge && ChangeList.menuCount === 1 && ChangeList.ending.length > 0
                reason: !ChangeList.canKeepLarge ? pane.whyNotLarge : ChangeList.menuCount > 1 ? "Choose one file" : "Its name has no ending, or one that can't be shown"
                onTriggered: ChangeList.keepLarge("ending")
            }
            MenuSeparator {}
            MenuItem { objectName: "menuCopyPath"; text: ChangeList.menuCount > 1 ? "Copy the paths" : "Copy the path"; enabled: ChangeList.menuCount > 0; onTriggered: pane.copyPaths(true) }
            MenuItem { objectName: "menuCopyInside"; text: ChangeList.menuCount > 1 ? "Copy the paths in the repository" : "Copy the path in the repository"; enabled: ChangeList.menuCount > 0; onTriggered: pane.copyPaths(false) }
            MenuSeparator {}
            MenuItem {
                text: "Open in the editor"
                enabled: ChangeList.menuCanOpen
                reason: ChangeList.menuCount > 1 ? "Choose one file" : "The file is deleted"
                onTriggered: ChangeList.openOutside("editor")
            }
            MenuItem {
                text: "Open with its usual program"
                enabled: ChangeList.menuCanOpen
                reason: ChangeList.menuCount > 1 ? "Choose one file" : "The file is deleted"
                onTriggered: ChangeList.openOutside("usual")
            }
            MenuItem {
                text: Session.system === "macos" ? "Show in Finder" : Session.system === "windows" ? "Show in Explorer" : "Show in the file manager"
                enabled: ChangeList.menuCanOpen
                reason: ChangeList.menuCount > 1 ? "Choose one file" : "The file is deleted"
                onTriggered: ChangeList.openOutside("folder")
            }
        }
    }

    Button {
        id: aside

        objectName: "stashRow"
        anchors { left: parent.left; leftMargin: Theme.space12; right: parent.right; rightMargin: Theme.space12; bottom: box.top; bottomMargin: visible ? Theme.space8 : 0 }
        visible: Stashed.there
        height: visible ? implicitHeight : 0
        glyph: "stash"
        text: Stashed.shown ? "Hide stashed changes" : "Stashed changes"
        onClicked: Stashed.show(!Stashed.shown)
        Accessible.description: Stashed.words
    }
    CommitForm {
        id: box

        objectName: "commitForm"
        anchors { left: parent.left; right: parent.right; bottom: parent.bottom }
        mostHeight: pane.height - line.y - 3 * Theme.rowFile - aside.height
        hidden: ChangeList.hidden
    }
}
