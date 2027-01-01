import QtQuick
import AsyaForGit

// What all rows of a diff have in common: worked out once, and not for each row.
QtObject {
    id: layout

    property bool choosable: false
    property bool marks: true
    property bool wraps: true
    property int digits: 1
    property real offset: 0

    readonly property real lineHeight: Theme.rowDiff
    readonly property int choosingWidth: choosable ? Theme.diffChoiceColumn : 0
    readonly property int numberWidth: Math.max(Theme.diffNumberColumn, Math.ceil(digits * digit.advanceWidth) + Theme.space16)
    readonly property real letter: Math.max(1, code.advanceWidth)

    // The places are those of `shims/code_line.cpp`: inks for keyword, string, number, type, comment, hidden character, plain text and the match
    // the search stands at; grounds for a changed word, a match and that match; ink and ground of what is selected.
    // In a contrast theme these grounds would be the window's own. See-through, they are drawn as lines under the text.
    function palette(word: color): string {
        return [
            Theme.codeKeyword, Theme.codeString, Theme.codeNumber, Theme.codeType, Theme.codeComment, Theme.warning, Theme.text, Theme.accentOn,
            Theme.contrast ? Theme.none : word, Theme.contrast ? Theme.none : Theme.selectionInactive, Theme.accentFill, Theme.selectionText, Theme.selection
        ].map(colour => String(colour)).join(" ")
    }
    readonly property string addedPalette: palette(Theme.diffAddGutter)
    readonly property string deletedPalette: palette(Theme.diffDeleteGutter)

    readonly property TextMetrics digitMetrics: TextMetrics {
        id: digit

        font.family: Theme.monoFontFamily
        font.pixelSize: Theme.textSm
        text: "0"
    }
    readonly property TextMetrics codeMetrics: TextMetrics {
        id: code

        font.family: Theme.monoFontFamily
        font.pixelSize: Theme.mono
        text: "0"
    }
}
