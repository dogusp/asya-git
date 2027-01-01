pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Templates as T
import AsyaForGit

// The diff of one file, as `spot` has it: "changes", "history" or "preview". Rust says which file it is, what its rows are, and what is chosen,
// selected and found; here are the places of the pointer and the keys.
//
// Only the rows in sight exist, whatever the file has.
FocusScope {
    id: view

    required property string spot
    // The round corners of the window, which the rows stay away from.
    property int corner: 0
    readonly property alias model: diff
    readonly property alias list: rows
    readonly property bool searching: search.visible

    // The keyboard moves the row; what is selected begins where Shift was pressed first.
    property int rangeFrom: -1
    property int columnUnder: 0

    DiffList {
        id: diff

        spot: view.spot
        onGoTo: (row, centred) => {
            rows.currentIndex = row
            rows.positionViewAtIndex(row, centred ? ListView.Center : ListView.Beginning)
        }
        onModelReset: {
            view.rangeFrom = -1
            shape.offset = 0
            rows.widest = 0
            // An open menu was for a row that is another one now.
            context.forget()
        }
    }
    DiffLayout {
        id: shape

        choosable: diff.choosable
        marks: diff.marks
        wraps: diff.wraps
        digits: diff.digits
    }

    function topRow(): int {
        return Math.max(0, rows.indexAt(1, rows.contentY + 1))
    }
    function find() {
        if (diff.state !== "text")
            return
        search.visible = true
        search.start()
    }
    function endSearch() {
        search.visible = false
        search.text = ""
        diff.search("", 0)
        rows.forceActiveFocus(Qt.OtherFocusReason)
    }

    Connections {
        target: Commands
        enabled: view.visible

        function onAsked(name) {
            if (name === "find")
                view.find()
        }
    }

    DiffHeader {
        id: header

        objectName: "diffHeader"
        anchors { left: parent.left; right: parent.right; top: parent.top }
        visible: diff.state !== "nothing"
        height: visible ? implicitHeight : 0
        folder: diff.folder
        name: diff.name
        change: diff.change
        sideBySide: diff.sideBySide
        hideWhitespace: diff.hideWhitespace
        wraps: diff.wraps
        whole: diff.whole
        expandable: diff.expandable
        onSideBySideAsked: (on) => diff.showSideBySide(on, view.topRow())
        onWhitespaceAsked: (shown) => diff.showWhitespace(shown)
        onWrapAsked: (on) => diff.wrapLines(on)
        onWholeAsked: (on) => diff.showWhole(on, view.topRow())
        onSearchAsked: view.find()
    }
    Column {
        id: above

        anchors { left: parent.left; right: parent.right; top: header.bottom }

        Tabs {
            objectName: "diffParts"
            width: parent.width
            visible: diff.parts.length > 1
            name: "The file before and after"
            tabs: diff.parts.map(part => ({ text: part }))
            currentIndex: diff.part
            onAsked: (index) => diff.showPart(index)
        }
        Repeater {
            model: diff.notes

            Label {
                required property string modelData

                objectName: "diffNote"
                width: above.width
                leftPadding: Theme.space12
                rightPadding: Theme.space12
                topPadding: Theme.space4
                bottomPadding: Theme.space4
                textStyle: Label.Sm
                tone: Label.Muted
                text: modelData
                wrapMode: Text.Wrap
            }
        }
        DiffSearch {
            id: search

            objectName: "diffSearchBar"
            width: parent.width
            visible: false
            found: diff.found
            foundAt: diff.foundAt
            foundMore: diff.foundMore
            answered: diff.answered
            onSearched: (text) => diff.search(text, view.topRow())
            onWentOn: (forward) => diff.searchOn(forward)
            onClosed: view.endSearch()
        }
    }

    Item {
        id: body

        anchors { left: parent.left; right: parent.right; top: above.bottom; bottom: parent.bottom; bottomMargin: view.corner }
        visible: diff.state === "text"

        // Under the list: the buttons of its rows take their clicks first, and the list takes none.
        MouseArea {
            id: pointer

            // "choice", "numbers" or "text"; what was pressed stays until it is let go.
            property string zone
            property string doing
            property int hoveredBar: -1

            // The row at a height, the last one under the end.
            function rowAt(y: real): int {
                const inside = Math.max(0, Math.min(rows.height - 1, y)) + rows.contentY
                const found = rows.indexAt(1, inside)
                return found >= 0 ? found : rows.count - 1
            }
            function columnAt(x: real, item: DiffRow): DiffColumn {
                return item.isPair && x >= item.newSide.x ? item.newSide : item.oldSide
            }
            function zoneAt(x: real, y: real): string {
                const item = rows.itemAt(1, y + rows.contentY) as DiffRow
                if (!item || item.head)
                    return ""
                const side = columnAt(x, item)
                const inside = x - side.x
                return inside < shape.choosingWidth ? "choice" : inside < shape.choosingWidth + side.numbersWidth ? "numbers" : "text"
            }
            function look(x: real, y: real) {
                zone = zoneAt(x, y)
                hoveredBar = zone === "choice" ? rowAt(y) : -1
            }
            function select(x: real, y: real, goesOn: bool) {
                const row = rowAt(y)
                const item = rows.itemAtIndex(row) as DiffRow
                if (!item || item.head) {
                    if (goesOn && row >= 0)
                        diff.select(row, 0, view.columnUnder, true)
                    return
                }
                // A selection stays in the column it began in.
                const side = goesOn ? (view.columnUnder === 1 ? item.newSide : item.oldSide) : columnAt(x, item)
                if (!goesOn)
                    view.columnUnder = side === item.newSide ? 1 : 0
                diff.select(row, side.placeAt(x - side.x, y + rows.contentY - item.y), view.columnUnder, goesOn)
            }
            function go(x: real, y: real) {
                if (doing === "numbers")
                    diff.moveChoice(rowAt(y))
                else if (doing === "text")
                    select(x, y, true)
            }

            anchors.fill: parent
            hoverEnabled: true
            acceptedButtons: Qt.LeftButton
            preventStealing: true
            cursorShape: zone === "text" ? Qt.IBeamCursor : zone.length > 0 && diff.choosable ? Qt.PointingHandCursor : Qt.ArrowCursor

            onPressed: (mouse) => {
                rows.byKeys = false
                rows.forceActiveFocus(Qt.MouseFocusReason)
                look(mouse.x, mouse.y)
                const row = rowAt(mouse.y)
                if (row < 0)
                    return
                const item = rows.itemAtIndex(row) as DiffRow
                const goesOn = (mouse.modifiers & Qt.ShiftModifier) !== 0 && diff.selecting
                doing = ""
                if (zone === "choice") {
                    diff.toggle(row, true)
                } else if (zone === "numbers") {
                    if (diff.beginChoice(row, item && columnAt(mouse.x, item) === item.newSide ? 1 : 0))
                        doing = "numbers"
                } else if (zone === "text") {
                    doing = "text"
                    select(mouse.x, mouse.y, goesOn)
                } else {
                    diff.selectNothing()
                }
                rows.currentIndex = row
                view.rangeFrom = -1
            }
            onPositionChanged: (mouse) => {
                if (pressed)
                    go(mouse.x, mouse.y)
                else
                    look(mouse.x, mouse.y)
            }
            onReleased: {
                if (doing === "numbers")
                    diff.endChoice()
                doing = ""
            }
            onCanceled: {
                if (doing === "numbers")
                    diff.dropChoice()
                doing = ""
            }
            onExited: hoveredBar = -1
            onDoubleClicked: (mouse) => {
                const row = rowAt(mouse.y)
                const item = rows.itemAtIndex(row) as DiffRow
                if (!item || item.head || zoneAt(mouse.x, mouse.y) !== "text")
                    return
                const side = columnAt(mouse.x, item)
                diff.selectWord(row, side.placeAt(mouse.x - side.x, mouse.y + rows.contentY - item.y), side === item.newSide ? 1 : 0)
                doing = ""
            }

            // Past an edge the rows go on under what is held.
            Timer {
                readonly property int step: pointer.mouseY < 0 ? -1 : pointer.mouseY > pointer.height ? 1 : 0

                running: pointer.pressed && pointer.doing.length > 0 && step !== 0
                interval: Theme.dropScrollPause
                repeat: true
                onTriggered: {
                    const last = Math.max(rows.originY, rows.originY + rows.contentHeight - rows.height)
                    rows.contentY = Math.max(rows.originY, Math.min(last, rows.contentY + 3 * step * shape.lineHeight))
                    pointer.go(pointer.mouseX, pointer.mouseY)
                }
            }
        }
        ListView {
            id: rows

            property bool byKeys: false
            // In letters, of the rows that were seen so far.
            property int widest: 0
            readonly property real room: {
                const side = diff.sideBySide ? width / 2 : width
                const numbers = shape.numberWidth * (diff.sideBySide ? 1 : 2)
                return Math.max(1, side - shape.choosingWidth - numbers - Theme.diffSignColumn)
            }
            readonly property real furthest: diff.wraps ? 0 : Math.max(0, (widest + 1) * shape.letter - room)

            function slide(to: real) {
                shape.offset = Math.max(0, Math.min(furthest, to))
            }
            function goTo(to: int, extends_: bool) {
                if (count === 0)
                    return
                const next = Math.max(0, Math.min(count - 1, to))
                if (extends_) {
                    if (view.rangeFrom < 0)
                        view.rangeFrom = Math.max(0, currentIndex)
                    diff.selectRows(view.rangeFrom, next, view.columnUnder)
                } else {
                    view.rangeFrom = -1
                }
                byKeys = true
                currentIndex = next
                positionViewAtIndex(next, ListView.Contain)
            }
            function openMore(): bool {
                const item = currentItem as DiffRow
                if (!item || item.opens.length === 0)
                    return false
                diff.expand(currentIndex, "all")
                return true
            }

            objectName: "diffRows"
            anchors { left: parent.left; right: parent.right; top: parent.top; bottom: parent.bottom; bottomMargin: across.visible ? across.height : 0 }
            focus: true
            activeFocusOnTab: true
            clip: true
            reuseItems: true
            boundsBehavior: Flickable.StopAtBounds
            acceptedButtons: Qt.NoButton
            keyNavigationEnabled: false
            highlightFollowsCurrentItem: false
            highlightMoveDuration: 0
            currentIndex: -1
            cacheBuffer: 10 * Theme.rowDiff
            model: diff
            delegate: DiffRow {
                layout: shape
                current: ListView.isCurrentItem
                showsRing: rows.activeFocus && rows.byKeys
                hunkHovered: pointer.hoveredBar === index
                onExpandAsked: (index, how) => diff.expand(index, how)

                readonly property int lettersHere: Math.max(letters, otherLetters)
                onLettersHereChanged: if (lettersHere > rows.widest) rows.widest = lettersHere
                Component.onCompleted: if (lettersHere > rows.widest) rows.widest = lettersHere
            }

            T.ScrollBar.vertical: ScrollBar {}

            onActiveFocusChanged: {
                if (!activeFocus)
                    return
                byKeys = !pointer.pressed
                if (currentIndex < 0 && count > 0)
                    currentIndex = view.topRow()
            }
            onFurthestChanged: slide(shape.offset)

            Keys.onPressed: (event) => {
                const ctrl = event.modifiers & Qt.ControlModifier
                const shift = (event.modifiers & Qt.ShiftModifier) !== 0
                const page = Math.max(1, Math.floor(height / Theme.rowDiff) - 1)
                if (event.modifiers & (Qt.AltModifier | Qt.MetaModifier))
                    return
                event.accepted = true
                if (ctrl && event.key === Qt.Key_C && !shift)
                    diff.copy()
                else if (ctrl && event.key === Qt.Key_A && !shift)
                    diff.selectAll()
                else if (ctrl && event.key === Qt.Key_Home)
                    goTo(0, shift)
                else if (ctrl && event.key === Qt.Key_End)
                    goTo(count - 1, shift)
                else if (ctrl)
                    event.accepted = false
                else if (event.key === Qt.Key_Up)
                    goTo(currentIndex - 1, shift)
                else if (event.key === Qt.Key_Down)
                    goTo(currentIndex + 1, shift)
                else if (event.key === Qt.Key_PageUp)
                    goTo(currentIndex - page, shift)
                else if (event.key === Qt.Key_PageDown)
                    goTo(currentIndex + page, shift)
                else if (event.key === Qt.Key_Home)
                    goTo(0, shift)
                else if (event.key === Qt.Key_End)
                    goTo(count - 1, shift)
                else if (event.key === Qt.Key_Left && furthest > 0)
                    slide(shape.offset - 8 * shape.letter)
                else if (event.key === Qt.Key_Right && furthest > 0)
                    slide(shape.offset + 8 * shape.letter)
                else if (event.key === Qt.Key_Space && diff.choosable && currentIndex >= 0) {
                    byKeys = true
                    diff.toggle(currentIndex, shift)
                } else if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter)
                    event.accepted = openMore()
                else if (event.key === Qt.Key_Escape)
                    event.accepted = diff.selectNothing()
                else
                    event.accepted = false
            }

            WheelHandler {
                orientation: Qt.Horizontal
                acceptedDevices: PointerDevice.Mouse | PointerDevice.TouchPad
                enabled: rows.furthest > 0
                target: null
                onWheel: (event) => rows.slide(shape.offset - (event.pixelDelta.x !== 0 ? event.pixelDelta.x : event.angleDelta.x / 2))
            }

            Accessible.role: Accessible.List
            Accessible.name: "Changes in " + diff.name
            Accessible.description: diff.choosable ? "Space includes a line, Shift+Space all lines of its part" : ""
        }
        ScrollBar {
            id: across

            objectName: "diffAcross"
            anchors { left: parent.left; right: parent.right; bottom: parent.bottom }
            orientation: Qt.Horizontal
            visible: rows.furthest > 0
            size: rows.room / (rows.room + rows.furthest)
            position: shape.offset / (rows.room + rows.furthest)
            onPositionChanged: if (pressed) rows.slide(position * (rows.room + rows.furthest))
        }

        ContextMenu {
            id: context

            property DiffRow row: null

            function forget() { row = null }

            keyPlace: {
                const item = rows.currentItem
                return Qt.point(Theme.space14, item ? Math.max(0, Math.min(height, item.y + item.height - rows.contentY)) : 0)
            }
            onWanted: (x, y, byKeyboard) => {
                if (!byKeyboard) {
                    rows.byKeys = false
                    rows.forceActiveFocus(Qt.MouseFocusReason)
                    rows.currentIndex = pointer.rowAt(y)
                }
                row = rows.currentItem as DiffRow
            }
            menu: Menu {
                title: "Diff"

                MenuItem {
                    text: "Copy"
                    keys: "Ctrl+C"
                    enabled: diff.selecting
                    reason: "No text is selected"
                    onTriggered: diff.copy()
                }
                MenuItem {
                    text: "Select all"
                    keys: "Ctrl+A"
                    onTriggered: diff.selectAll()
                }
                MenuSeparator { visible: diff.choosable }
                MenuItem {
                    objectName: "toggleLine"
                    visible: diff.choosable
                    enabled: (context.row?.picked ?? 0) > 0 || (context.row?.otherPicked ?? 0) > 0
                    reason: "This line did not change"
                    text: context.row?.picked === 2 || context.row?.otherPicked === 2 ? "Include this line" : "Leave this line out"
                    keys: "Space"
                    onTriggered: diff.toggle(rows.currentIndex, false)
                }
                MenuItem {
                    objectName: "toggleHunk"
                    visible: diff.choosable
                    enabled: (context.row?.bar ?? 0) > 0
                    reason: "Choose a line of it first"
                    text: context.row?.bar === 1 ? "Leave this part out" : "Include this part"
                    keys: "Shift+Space"
                    onTriggered: diff.toggle(rows.currentIndex, true)
                }
                MenuSeparator { visible: diff.choosable }
                MenuItem {
                    objectName: "discardLine"
                    visible: diff.choosable
                    danger: true
                    enabled: (context.row?.picked ?? 0) > 0 || (context.row?.otherPicked ?? 0) > 0
                    reason: "This line did not change"
                    text: "Discard this line…"
                    onTriggered: diff.discard(rows.currentIndex, false)
                }
                MenuItem {
                    objectName: "discardHunk"
                    visible: diff.choosable
                    danger: true
                    enabled: (context.row?.bar ?? 0) > 0
                    reason: "Choose a line of it first"
                    text: "Discard this part…"
                    onTriggered: diff.discard(rows.currentIndex, true)
                }
                MenuSeparator { visible: context.row?.head ?? false }
                MenuItem {
                    visible: context.row?.opens === "both" || context.row?.opens === "up"
                    text: "Show more lines above this part"
                    onTriggered: diff.expand(rows.currentIndex, "up")
                }
                MenuItem {
                    visible: context.row?.opens === "both" || context.row?.opens === "down"
                    text: "Show more lines below the part before"
                    onTriggered: diff.expand(rows.currentIndex, "down")
                }
                MenuItem {
                    visible: String(context.row?.opens ?? "").length > 0
                    text: "Show all hidden lines here"
                    keys: "Enter"
                    onTriggered: diff.expand(rows.currentIndex, "all")
                }
            }
        }
    }

    Loader {
        anchors { left: parent.left; right: parent.right; top: above.bottom; bottom: parent.bottom }
        active: diff.state === "picture"
        visible: active

        sourceComponent: DiffPictures {
            objectName: "diffPictures"
            before: diff.oldPicture
            after: diff.newPicture
            beforeSize: diff.oldSize
            afterSize: diff.newSize
        }
    }

    // Words in the middle.
    Column {
        anchors { left: parent.left; right: parent.right; margins: Theme.space24; verticalCenter: body.verticalCenter }
        spacing: Theme.space8
        visible: diff.state === "words" || diff.state === "large" || diff.state === "missing" || diff.state === "failed" || diff.state === "nothing"

        Label {
            objectName: "diffTitle"
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            textStyle: Label.Heading
            text: diff.state === "nothing" ? "No file is chosen" : diff.title
            wrapMode: Text.Wrap
        }
        Label {
            objectName: "diffText"
            width: parent.width
            visible: text.length > 0
            horizontalAlignment: Text.AlignHCenter
            tone: Label.Muted
            text: diff.text
            wrapMode: Text.Wrap
        }
        Label {
            objectName: "diffDetails"
            anchors.horizontalCenter: parent.horizontalCenter
            width: Math.min(parent.width, Theme.dialogWide)
            visible: text.length > 0
            textStyle: Label.Mono
            tone: Label.Muted
            text: diff.details
            wrapMode: Text.WrapAnywhere
            maximumLineCount: 8
            elide: Text.ElideRight
        }
        Button {
            objectName: "diffAction"
            anchors.horizontalCenter: parent.horizontalCenter
            visible: diff.state === "large" || diff.state === "missing" || diff.state === "failed"
            text: diff.state === "large" ? "Show anyway" : diff.state === "missing" ? "Get it" : "Try again"
            onClicked: {
                if (diff.state === "large")
                    diff.showAnyway()
                else if (diff.state === "missing")
                    diff.getContents()
                else
                    diff.readAgain()
            }
        }
    }
    Spinner {
        objectName: "diffSpinner"
        anchors.centerIn: body
        // Most diffs are there before anybody could read this.
        running: diff.state === "loading" && patience.over
        text: "Reading the diff…"

        Timer {
            id: patience

            property bool over: false

            interval: Theme.tooltipDelay
            running: diff.state === "loading"
            onRunningChanged: if (running) over = false
            onTriggered: over = true
        }
    }
}
