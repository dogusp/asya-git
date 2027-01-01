pragma ComponentBehavior: Bound

import QtQuick
import AsyaForGit

// One side of a row of a diff, or the only one: choosing column, numbers, sign, text. It draws and nothing more; the pointer and the keyboard are
// the view's, which asks for `zoneAt` and `placeAt`.
Item {
    id: column

    // Of the view, the same for all rows.
    required property DiffLayout layout
    // "same", "added", "deleted"; empty for a side that has nothing here.
    required property string change
    required property int number
    // The second number, in one column. Less than 0 for no room for it.
    property int secondNumber: -1
    required property string code
    required property var runs
    // 0 no choice, 1 in the commit, 2 not.
    required property int picked
    required property int from
    required property int to
    // The pointer is over the choosing column of this hunk.
    property bool hunkHovered: false

    readonly property bool isAdded: change === "added"
    readonly property bool isChanged: isAdded || change === "deleted"
    readonly property int numbersWidth: layout.numberWidth * (secondNumber >= 0 ? 2 : 1)
    readonly property real codeLeft: layout.choosingWidth + numbersWidth + Theme.diffSignColumn

    function placeAt(x: real, y: real): int {
        return line.positionAt(x - codeLeft, y)
    }

    implicitHeight: line.implicitHeight

    Rectangle {
        objectName: "ground"
        anchors.fill: parent
        color: column.change.length === 0 ? Theme.raised : column.isAdded ? Theme.diffAdd : column.isChanged ? Theme.diffDelete : Theme.none
    }
    Rectangle {
        width: column.layout.choosingWidth + column.numbersWidth
        height: parent.height
        visible: column.isChanged
        color: column.isAdded ? Theme.diffAddGutter : Theme.diffDeleteGutter
    }
    Rectangle {
        objectName: "choice"
        width: column.layout.choosingWidth
        height: parent.height
        visible: column.picked > 0
        color: column.picked === 1 ? (column.hunkHovered ? Theme.accentFillHover : Theme.accentFill) : column.hunkHovered ? Theme.selectionInactive : Theme.none
        border.width: column.picked === 1 ? 0 : Theme.borderWidth
        border.color: Theme.borderStrong

        Icon {
            objectName: "choiceMark"
            anchors.horizontalCenter: parent.horizontalCenter
            y: Math.round((column.layout.lineHeight - height) / 2)
            size: Theme.iconSmall
            glyph: column.picked === 1 && column.layout.marks ? "check" : ""
            color: Theme.accentOn
        }
    }

    component Number: Text {
        property int number

        width: column.layout.numberWidth - Theme.space8
        height: column.layout.lineHeight
        visible: number > 0
        text: number
        textFormat: Text.PlainText
        font.family: Theme.monoFontFamily
        font.pixelSize: Theme.textSm
        color: column.isChanged ? Theme.textSoft : Theme.muted
        horizontalAlignment: Text.AlignRight
        verticalAlignment: Text.AlignVCenter
        Accessible.ignored: true
    }
    Number {
        objectName: "number"
        x: column.layout.choosingWidth
        number: column.number
    }
    Number {
        objectName: "secondNumber"
        x: column.layout.choosingWidth + column.layout.numberWidth
        number: column.secondNumber
    }
    Text {
        objectName: "sign"
        x: column.layout.choosingWidth + column.numbersWidth
        width: Theme.diffSignColumn
        height: column.layout.lineHeight
        visible: column.isChanged
        text: column.isAdded ? "+" : "\u2212"
        textFormat: Text.PlainText
        font.family: Theme.monoFontFamily
        font.pixelSize: Theme.mono
        color: Theme.text
        horizontalAlignment: Text.AlignHCenter
        verticalAlignment: Text.AlignVCenter
        Accessible.ignored: true
    }
    CodeLine {
        id: line

        objectName: "code"
        x: column.codeLeft
        width: Math.max(0, parent.width - x)
        height: parent.height
        clip: true
        text: column.code
        runs: column.runs
        colours: column.isAdded ? column.layout.addedPalette : column.layout.deletedPalette
        family: Theme.monoFontFamily
        pixels: Theme.mono
        lineHeight: column.layout.lineHeight
        room: width
        wraps: column.layout.wraps
        offset: column.layout.offset
        from: column.from
        to: column.to
    }
}
