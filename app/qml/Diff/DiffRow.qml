pragma ComponentBehavior: Bound

import QtQuick
import AsyaForGit

// A row of a diff: the head of a hunk, a line, or a line of each file beside the other. It has one of each part and shows what it needs, so that it
// can be used again for another row.
Item {
    id: row

    required property int index
    required property bool head
    required property int columns
    required property string heading
    required property string hidden
    // What can be shown more of here: "both", "up", "down", "all" or nothing.
    required property string opens
    required property string change
    required property int oldNumber
    required property int newNumber
    required property string code
    required property var runs
    required property int picked
    required property int from
    required property int to
    required property int letters
    required property string otherChange
    required property int otherNumber
    required property string otherCode
    required property var otherRuns
    required property int otherPicked
    required property int otherFrom
    required property int otherTo
    required property int otherLetters
    required property int bar
    required property string spoken

    property DiffLayout layout
    property bool current: false
    property bool showsRing: false
    property bool hunkHovered: false

    signal expandAsked(int index, string how)

    readonly property bool isPair: columns === 2
    readonly property alias oldSide: first
    readonly property alias newSide: second

    width: ListView.view?.width ?? 0
    height: head ? Theme.rowFile : Math.max(first.implicitHeight, isPair ? second.implicitHeight : 0)

    Rectangle {
        objectName: "headGround"
        anchors.fill: parent
        visible: row.head
        color: Theme.raised
        border.width: Theme.contrast ? Theme.borderWidth : 0
        border.color: Theme.border

        Row {
            x: Theme.space4
            anchors.verticalCenter: parent.verticalCenter
            spacing: Theme.space4

            component Opens: IconButton {
                property string how

                height: Theme.controlSm
                inRow: true
                onClicked: row.expandAsked(row.index, how)
            }
            Opens {
                objectName: "expandUp"
                visible: row.opens === "both" || row.opens === "up"
                how: "up"
                glyph: "chevron-up"
                text: "Show more lines above this part"
            }
            Opens {
                objectName: "expandDown"
                visible: row.opens === "both" || row.opens === "down"
                how: "down"
                glyph: "chevron-down"
                text: "Show more lines below the part before"
            }
            Opens {
                objectName: "expandAll"
                visible: row.opens.length > 0
                how: "all"
                glyph: "more"
                text: "Show all hidden lines here"
            }
            Label {
                objectName: "hiddenWords"
                anchors.verticalCenter: parent.verticalCenter
                visible: text.length > 0
                leftPadding: Theme.space4
                rightPadding: Theme.space8
                textStyle: Label.Sm
                tone: Label.Muted
                text: row.hidden
                Accessible.ignored: true
            }
            Label {
                objectName: "heading"
                anchors.verticalCenter: parent.verticalCenter
                width: Math.max(0, Math.min(Math.ceil(implicitWidth), row.width - x - Theme.space12))
                leftPadding: row.opens.length > 0 ? 0 : Theme.space8
                textStyle: Label.Mono
                tone: Label.Muted
                text: row.heading
                elide: Text.ElideRight
                Accessible.ignored: true
            }
        }
    }
    DiffColumn {
        id: first

        objectName: "left"
        width: row.isPair ? Math.floor(row.width / 2) : row.width
        height: parent.height
        visible: !row.head
        layout: row.layout
        change: row.change
        number: row.oldNumber
        secondNumber: row.isPair ? -1 : row.newNumber
        code: row.code
        runs: row.runs
        picked: row.picked
        from: row.from
        to: row.to
        hunkHovered: row.hunkHovered
    }
    DiffColumn {
        id: second

        objectName: "right"
        x: first.width
        width: row.width - x
        height: parent.height
        visible: row.isPair && !row.head
        layout: row.layout
        change: row.otherChange
        number: row.otherNumber
        code: row.otherCode
        runs: row.otherRuns
        picked: row.otherPicked
        from: row.otherFrom
        to: row.otherTo
        hunkHovered: row.hunkHovered
    }
    Rectangle {
        x: first.width
        width: Theme.borderWidth
        height: parent.height
        visible: second.visible
        color: Theme.border
    }
    FocusRing {
        shown: row.current && row.showsRing
        inside: true
    }

    Accessible.role: Accessible.ListItem
    Accessible.name: spoken
    Accessible.selectable: picked > 0 || otherPicked > 0
    Accessible.selected: picked === 1 || otherPicked === 1
}
