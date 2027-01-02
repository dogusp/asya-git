pragma ComponentBehavior: Bound

import QtQuick
import AsyaForGit

// The list of repositories under its button, in the place of the sidebar: lately opened ones, then all by service and owner. Typing filters, the arrows move, Enter or a
// click opens, the menu of a row has the rest. One whose folder is gone leads to the ways out.
Foldout {
    id: foldout

    // What the delegate at this place shows, or null.
    function rowAt(index: int): var {
        // The current one is there even when it was scrolled out of sight.
        return index === pane.currentIndex ? pane.view.currentItem : pane.view.itemAtIndex(index)
    }
    function openRow(row: var) {
        // The second tap of a double one comes after the first has closed it.
        if (!row || !foldout.opened)
            return
        foldout.close()
        if (row.missing)
            Repository.want("locate-repository", row.key)
        else
            Repository.open(row.key)
    }

    docked: true
    name: "Repositories"
    initialFocusItem: search.input

    RepositoryList {
        id: repositories

        // Another filter starts at its first match, and a change from elsewhere leaves the keyboard where it is.
        onFoundChanged: if (search.text.length > 0 || pane.currentIndex < 0) pane.currentIndex = first
    }

    Row {
        id: bar

        x: Theme.space12
        y: Theme.space12
        width: parent.width - 2 * Theme.space12
        spacing: Theme.space8

        SearchField {
            id: search

            objectName: "repositoryFilter"
            width: parent.width - add.width - parent.spacing
            list: pane
            found: repositories.found
            onEdited: {
                repositories.filter(text)
                pane.currentIndex = repositories.first
            }
        }
        Button {
            id: add

            objectName: "repositoryAdd"
            glyph: "chevron-down"
            text: "Add"
            onClicked: {
                addMenu.active = true
                const menu = addMenu.item as Menu
                menu.openAt(add, 0, add.height, visualFocus)
            }
            Accessible.role: Accessible.ButtonMenu
            Accessible.name: "Add a repository"
        }
    }
    Loader {
        id: addMenu

        active: false
        sourceComponent: Menu {
            title: "Add a repository"
            onActed: foldout.close()

            CommandItem { command: "clone-repository" }
            CommandItem { command: "new-repository" }
            CommandItem { command: "add-repository" }
        }
    }

    ListPane {
        id: pane

        objectName: "repositoryList"
        anchors { left: parent.left; right: parent.right; top: bar.bottom; topMargin: Theme.space8; bottom: parent.bottom }
        name: "Repositories"
        model: repositories
        groupRole: "group"
        filter: search
        emptyText: repositories.filtered ? "No repository has this in its name" : "No repositories yet. Add one to begin."
        Component.onCompleted: {
            currentIndex = repositories.first
            view.positionViewAtIndex(Math.max(0, currentIndex), ListView.Contain)
        }
        onOpened: (index) => foldout.openRow(foldout.rowAt(index))
        onTapped: (index) => foldout.openRow(foldout.rowAt(index))
        menu: Menu {
            id: rowMenu

            // Of the row it was opened on, which can move or go while it is open.
            property string key
            property bool missing: false
            // The one the window shows.
            property bool isOpen: false
            property string whyNoPage

            title: "Repository"
            onAboutToShow: {
                const row = foldout.rowAt(pane.menuIndex)
                key = row?.key ?? ""
                missing = row?.missing ?? false
                isOpen = row?.opened ?? false
                whyNoPage = Repository.whyNoPage(key)
            }

            MenuItem { text: rowMenu.missing ? "Find the folder…" : "Open"; onTriggered: foldout.openRow({ key: rowMenu.key, missing: rowMenu.missing }) }
            MenuSeparator {}
            MenuItem { text: "Open in the editor"; enabled: !rowMenu.missing; reason: "Its folder is missing"; onTriggered: Repository.showOutside(rowMenu.key, "editor") }
            MenuItem { text: "Open in the terminal"; enabled: !rowMenu.missing; reason: "Its folder is missing"; onTriggered: Repository.showOutside(rowMenu.key, "terminal") }
            MenuItem { text: Session.system === "macos" ? "Show in Finder" : Session.system === "windows" ? "Show in Explorer" : "Show in the file manager"; enabled: !rowMenu.missing; reason: "Its folder is missing"; onTriggered: Repository.showOutside(rowMenu.key, "files") }
            MenuItem { objectName: "repositoryBrowser"; text: "View in the browser"; enabled: rowMenu.whyNoPage.length === 0; reason: rowMenu.whyNoPage; onTriggered: Repository.showPage(rowMenu.key) }
            MenuSeparator {}
            MenuItem { text: "Copy the name"; onTriggered: Shell.copy(Repository.nameOf(rowMenu.key)) }
            MenuItem { text: "Copy the path"; onTriggered: Shell.copy(Repository.folderOf(rowMenu.key)) }
            MenuItem {
                text: "Give it another name…"
                onTriggered: {
                    const key = rowMenu.key
                    foldout.close()
                    Repository.want("rename-repository", key)
                }
            }
            MenuItem {
                objectName: "repositorySettings"
                text: "Settings…"
                enabled: rowMenu.isOpen && !rowMenu.missing
                reason: rowMenu.missing ? "Its folder is missing" : "Open it first"
                onTriggered: {
                    // They are those of the open one, and that can be another one by now.
                    const isOpen = rowMenu.key === Repository.key
                    foldout.close()
                    if (isOpen)
                        Commands.run("repository-settings")
                }
            }
            MenuSeparator {}
            MenuItem {
                text: "Remove…"
                danger: true
                onTriggered: {
                    const key = rowMenu.key
                    foldout.close()
                    Repository.removeAsking(key)
                }
            }
        }

        delegate: ListRow {
            id: row

            required property string key
            required property string name
            required property string folder
            required property string address
            required property bool missing
            required property bool opened
            required property bool changed
            required property int ahead
            required property int behind

            Icon {
                id: sign

                anchors.verticalCenter: parent.verticalCenter
                glyph: row.missing ? "warning" : row.opened ? "check" : "repository"
                color: row.onAccent ? row.ink : row.missing ? Theme.warning : row.inkSoft
            }
            Label {
                anchors { left: sign.right; leftMargin: Theme.space10; right: marks.left; rightMargin: Theme.space8; verticalCenter: parent.verticalCenter }
                text: row.name
                weight: row.opened ? Theme.weightSemiBold : Theme.weightRegular
                color: row.ink
                elide: Text.ElideRight
            }
            Row {
                id: marks

                anchors { right: parent.right; verticalCenter: parent.verticalCenter }
                spacing: Theme.space6

                Label { visible: row.missing; textStyle: Label.Sm; text: "Missing"; color: row.inkSoft }
                StateMark { visible: row.changed; change: "modified"; onAccent: row.onAccent }
                Pill { visible: row.ahead > 0; glyph: "arrow-up"; text: row.ahead }
                Pill { visible: row.behind > 0; glyph: "arrow-down"; text: row.behind }
            }
        }
    }
}
