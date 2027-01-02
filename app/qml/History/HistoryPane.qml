pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Window
import AsyaForGit

// The tab "History": the commits of what is checked out, or compared with another branch those that only one of the two has, and then at the foot
// what a merge would do. Rust reads the rows near the viewport; choosing some shows them in CommitView.
FocusScope {
    id: historyPane

    readonly property alias model: commits
    readonly property alias list: rows
    // The branches are shown instead of the commits.
    property bool choosing: false
    // The window asks for `compare`, maybe before this was made.
    property bool compareWanted: false

    signal compareTaken()

    // Rust has one signal for all that it shows, so `onOtherChanged` of the list itself would come with every row that is found. These change only when they
    // are others.
    readonly property string comparedWith: commits.other
    readonly property string repository: Repository.key
    onComparedWithChanged: search.text = ""
    onRepositoryChanged: {
        search.text = ""
        historyPane.closeBranches()
    }

    function takeWish() {
        if (!compareWanted)
            return
        compare()
        compareTaken()
    }
    onCompareWantedChanged: Qt.callLater(historyPane.takeWish)
    Component.onCompleted: Qt.callLater(historyPane.takeWish)

    function compare() {
        branch.input.forceActiveFocus(Qt.ShortcutFocusReason)
        branch.input.selectAll()
        choosing = true
    }
    function focusList() {
        rows.view.forceActiveFocus(Qt.ShortcutFocusReason)
    }
    // The branch of the row that is marked, by its name: the list can be another one by now.
    function chooseBranch() {
        const branch = (branches.view.currentItem as BranchChoiceRow)?.reference ?? ""
        if (!branch)
            return
        // If it is gone, the list of those that are there stays open.
        if (others.choose(branch))
            leaveBranches()
    }
    function leaveBranches() {
        closeBranches()
        focusList()
    }
    function closeBranches() {
        choosing = false
        if (branch.text.length === 0)
            return
        branch.text = ""
        others.filter("")
    }
    // The keyboard went elsewhere, not only from the field to the list.
    function lookWhereKeyboardIs() {
        if (choosing && !branch.input.activeFocus && !branches.view.activeFocus)
            closeBranches()
    }
    function report() {
        const view = rows.view
        const first = Math.max(0, Math.floor((view.contentY - view.originY) / Theme.rowCommit))
        commits.see(first, first + Math.ceil(view.height / Theme.rowCommit))
    }
    function shownTime(time: real, ago: string): string {
        return commits.absolute ? new Date(time).toLocaleString(Qt.locale(), Locale.ShortFormat).replace(/\u202f/g, "\u00a0") : ago
    }

    CommitList {
        id: commits

        onPlaced: (top, current, follows) => {
            pull.stop()
            rows.currentIndex = current
            rows.view.positionViewAtIndex(top, ListView.Beginning)
            // Where the user was looking stays, unless what they chose went somewhere.
            if (follows && current >= 0)
                rows.view.positionViewAtIndex(current, ListView.Contain)
            Qt.callLater(historyPane.report)
        }
        // The rows are others: what was pulled out of them may not be there any more.
        onModelReset: pull.stop()
    }
    BranchChoices { id: others }
    Connections {
        target: Commands

        function onAsked(name) {
            // The window shows the tab first.
            if (name === "history")
                Qt.callLater(historyPane.focusList)
        }
    }
    Connections {
        target: branch.input

        function onPressed() { historyPane.choosing = true }
        function onActiveFocusChanged() { Qt.callLater(historyPane.lookWhereKeyboardIs) }
    }
    Connections {
        target: branches.view

        function onActiveFocusChanged() { Qt.callLater(historyPane.lookWhereKeyboardIs) }
    }

    CommitBundle {
        id: bundle

        objectName: "pulledCommits"
        parent: historyPane.Window.contentItem
        count: commits.chosenCount
        onTaken: ids = commits.chosenCommits()
        // Esc in the list of branches ends it from there. While all of this goes, the handler can be gone already.
        onEnded: if (pull) pull.pulling = false
    }

    Timer {
        interval: 60000
        repeat: true
        running: historyPane.visible && !commits.absolute
        onTriggered: commits.tick()
    }

    SearchField {
        id: branch

        objectName: "compareBranch"
        anchors { left: parent.left; right: parent.right; top: parent.top; margins: Theme.space12; topMargin: Theme.space10 }
        placeholder: commits.comparing ? "Compared with " + commits.other : "Select branch to compare…"
        glyph: "branch"
        list: branches
        onEdited: {
            historyPane.choosing = true
            others.filter(text)
            branches.currentIndex = branches.count > 0 ? 0 : -1
        }
        Keys.onDownPressed: (event) => {
            event.accepted = !historyPane.choosing
            historyPane.choosing = true
        }
        // Empty, Esc goes back to the commits.
        Keys.onEscapePressed: (event) => {
            if (text.length > 0)
                clearText()
            else
                historyPane.leaveBranches()
            event.accepted = true
        }
    }
    ListPane {
        id: branches

        objectName: "compareBranches"
        anchors { left: parent.left; right: parent.right; top: branch.bottom; topMargin: Theme.space8; bottom: parent.bottom }
        visible: historyPane.choosing
        name: "Branches to compare with"
        model: others
        groupRole: "group"
        filter: branch
        emptyText: branch.text.length > 0 ? "No branch has this in its name" : "There is no other branch"
        onOpened: historyPane.chooseBranch()
        onTapped: historyPane.chooseBranch()
        Keys.onEscapePressed: historyPane.leaveBranches()

        delegate: BranchChoiceRow {}
    }

    Item {
        id: below

        anchors { left: parent.left; right: parent.right; top: branch.bottom; topMargin: Theme.space8; bottom: parent.bottom }
        visible: !historyPane.choosing

        Item {
            id: comparison

            width: parent.width
            height: visible ? sides.height + ends.height : 0
            visible: commits.comparing

            LinkButton {
                id: ends

                objectName: "endComparing"
                x: Theme.space12 - leftPadding
                width: Math.min(implicitWidth, parent.width - 2 * x)
                small: true
                text: "Stop comparing with " + commits.other
                onClicked: {
                    commits.endComparing()
                    historyPane.focusList()
                }
            }
            Tabs {
                id: sides

                objectName: "compareSides"
                anchors { left: parent.left; right: parent.right; top: ends.bottom }
                name: "Commits that only one branch has"
                tabs: [{ text: "Behind", count: commits.behind }, { text: "Ahead", count: commits.ahead }]
                currentIndex: commits.side
                onAsked: (index) => commits.showSide(index)
            }
        }
        SearchField {
            id: search

            objectName: "commitSearch"
            anchors { left: parent.left; right: parent.right; top: comparison.bottom; leftMargin: Theme.space12; rightMargin: Theme.space12; topMargin: commits.comparing ? Theme.space8 : 0 }
            placeholder: "Search commits"
            list: rows
            found: text.length === 0 || commits.looking ? "" : commits.count === 1 ? "1 commit" : commits.count + " commits"
            onEdited: wait.restart()

            Timer {
                id: wait

                interval: Theme.typingPause
                onTriggered: commits.lookFor(search.text)
            }
        }
        ListPane {
            id: rows

            objectName: "commitList"
            anchors { left: parent.left; right: parent.right; top: search.bottom; topMargin: Theme.space8; bottom: foot.top }
            name: commits.comparing ? "Commits that only " + (commits.side === 0 ? commits.other : commits.here) + " has" : "Commits"
            model: commits
            extended: true
            emptyText: commits.text.length > 0 ? commits.text
                     : commits.state === "loading" || commits.looking ? ""
                     : search.text.length > 0 ? "No commit fits these words"
                     : commits.comparing ? (commits.side === 0 ? commits.here : commits.other) + " has all commits of " + (commits.side === 0 ? commits.other : commits.here)
                     : "No commits yet"
            dropKeys: commits.rearrangeable ? ["commits"] : []
            dropsBetween: true
            onDropped: (index, place) => {
                if (place === ListPane.On)
                    commits.squashOnto(index)
                else
                    commits.putBefore(place === ListPane.Before ? index : index + 1)
            }
            Keys.onPressed: (event) => {
                if (event.key === Qt.Key_Escape && pull.pulling) {
                    pull.stop()
                    event.accepted = true
                    return
                }
                const moves = event.modifiers === Qt.AltModifier && (event.key === Qt.Key_Up || event.key === Qt.Key_Down)
                event.accepted = moves
                if (moves && !event.isAutoRepeat && commits.rearrangeable)
                    commits.shift(event.key === Qt.Key_Up ? -1 : 1)
            }
            onAllChosen: {
                commits.choose(0, ListPane.Only)
                commits.choose(rows.count - 1, ListPane.Range)
            }
            onChosen: (index, choice) => commits.choose(index, choice)
            menu: CommitMenu {
                history: commits
                pane: rows
            }

            delegate: CommitRow {
                id: row

                time: historyPane.shownTime(row.made, row.when)
            }

            // Commits are pulled onto another one, between two, or onto the branch in the toolbar. It belongs to the list, as rows come and go.
            DragHandler {
                id: pull

                property bool pulling: false

                function stop() {
                    pulling = false
                    bundle.cancel()
                }
                function letGo() {
                    pulling = false
                    bundle.end()
                }
                function begin() {
                    const at = rows.view.mapFromItem(rows, centroid.pressPosition)
                    const row = rows.view.itemAt(at.x + rows.view.contentX, at.y + rows.view.contentY) as CommitRow
                    if (!row?.ready)
                        return
                    // One that is not chosen is pulled alone.
                    if (!row.picked)
                        row.choose(Qt.NoModifier)
                    pulling = true
                    bundle.follow(centroid.scenePosition)
                }

                objectName: "pullCommits"
                target: null
                acceptedDevices: PointerDevice.Mouse | PointerDevice.TouchPad | PointerDevice.Stylus
                onActiveChanged: {
                    if (active)
                        begin()
                    else if (pulling)
                        // That it was taken away is told only after this, and then nothing is dropped.
                        Qt.callLater(pull.letGo)
                }
                onCanceled: stop()
                onCentroidChanged: if (active && pulling) bundle.follow(centroid.scenePosition)
            }

            Connections {
                target: rows.view

                function onContentYChanged() { Qt.callLater(historyPane.report) }
                function onHeightChanged() { Qt.callLater(historyPane.report) }
            }
        }
        Spinner {
            objectName: "commitsLoading"
            anchors { left: rows.left; leftMargin: Theme.space14; bottom: rows.bottom; bottomMargin: Theme.space10 }
            visible: commits.looking || commits.state === "loading"
            running: visible
            maximumWidth: rows.width - 2 * Theme.space14
            text: commits.looking ? "Looking for commits…" : "Reading the history…"
        }

        Column {
            id: foot

            anchors { left: parent.left; right: parent.right; bottom: parent.bottom }
            spacing: Theme.space8
            bottomPadding: visibleChildren.length > 0 ? Theme.space12 : 0

            Rectangle {
                width: parent.width
                height: Theme.borderWidth
                visible: merging.visible || cut.visible
                color: Theme.border
            }
            Label {
                id: cut

                objectName: "historyCut"
                x: Theme.space14
                width: parent.width - 2 * x
                visible: commits.limited || commits.cutOff && !commits.comparing
                textStyle: Label.Sm
                tone: Label.Muted
                wrapMode: Text.Wrap
                text: commits.limited ? "Only the first " + commits.count.toLocaleString(Qt.locale(), "f", 0) + " are shown. More words find fewer." : "Older commits are not listed."
            }
            Column {
                id: merging

                x: Theme.space12
                width: parent.width - 2 * x
                visible: commits.comparing && commits.foresight.length > 0
                spacing: Theme.space8

                Row {
                    width: parent.width
                    spacing: Theme.space8

                    Icon {
                        id: sign

                        y: Math.round((Theme.textMdLine - height) / 2)
                        glyph: commits.warns ? "warning" : "info"
                        color: commits.warns ? Theme.warning : Theme.muted
                    }
                    Label {
                        objectName: "foresight"
                        width: parent.width - sign.width - parent.spacing
                        textStyle: Label.Md
                        tone: Label.Soft
                        wrapMode: Text.Wrap
                        text: commits.foresight
                    }
                }
                Button {
                    objectName: "mergeBranch"
                    width: parent.width
                    visible: commits.mergeable
                    text: "Merge into"
                    subject: commits.here
                    onClicked: commits.merge()
                }
            }
        }
    }
}
