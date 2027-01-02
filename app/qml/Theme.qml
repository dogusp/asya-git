pragma Singleton

import QtQuick
import AsyaForGit

// The design tokens, exactly as docs/DESIGN.md §2 defines them. Views and controls take every colour, size and duration from
// here. app/tests/theme_matches_design.rs reads this file as text and compares it with DESIGN's tables, so a token stays on one
// line in the form it has now.
//
// The modes are decided in Rust and read from Session. Tests change them through the stand-in in qml/tests/mock.
QtObject {
    id: theme

    // --- Modes ---------------------------------------------------------------------------------------

    readonly property bool dark: Session.dark
    readonly property bool highContrast: Session.highContrast
    readonly property bool reduceMotion: Session.reduceMotion
    // A contrast theme of Windows: its colours take the place of all of ours.
    readonly property bool contrast: Session.contrastTheme
    readonly property real textScale: Session.textScale

    // --- Colours (§2.1) ------------------------------------------------------------------------------

    readonly property color window: contrast ? Session.contrastWindow : (dark ? "#323232" : "#ececec")
    readonly property color pane: contrast ? Session.contrastWindow : (dark ? "#1e1e1e" : "#ffffff")
    readonly property color raised: contrast ? Session.contrastWindow : (dark ? "#383838" : "#fafafa")

    readonly property color borderStrong: contrast ? Session.contrastWindowText : highContrast ? borderHighContrast : (dark ? "#656565" : "#b2b2b2")
    readonly property color border: contrast || highContrast ? borderStrong : (dark ? "#464646" : "#d5d5d5")
    // The strong border of the approved drawings stays under 3:1. Whoever asks for higher contrast gets 3:1 on every ground.
    readonly property color borderHighContrast: dark ? "#969696" : "#767676"

    readonly property color text: contrast ? Session.contrastWindowText : (dark ? "#e0e0e0" : "#242424")
    readonly property color textSoft: contrast ? Session.contrastWindowText : (dark ? "#d0d0d0" : "#3b3b3b")
    readonly property color muted: contrast || highContrast ? textSoft : (dark ? "#b4b4b4" : "#5f5f5f")
    readonly property color faint: contrast ? Session.contrastGrayText : (dark ? "#8a8a8a" : "#8a8a8a")

    // Worked out by the core from the accent that is chosen; DESIGN's values are those of Blue.
    readonly property color accent: contrast ? Session.contrastHotlight : Session.accent
    readonly property color accentHover: contrast ? Session.contrastHotlight : Session.accentHover
    readonly property color accentFill: contrast ? Session.contrastHighlight : Session.accentFill
    readonly property color accentFillHover: contrast ? Session.contrastHighlight : Session.accentFillHover
    readonly property color accentFillPress: contrast ? Session.contrastHighlight : Session.accentFillPress
    readonly property color accentOn: contrast ? Session.contrastHighlightText : Session.accentOn
    readonly property color controlOn: contrast ? Session.contrastHighlight : Session.controlOn

    // On the quiet choice stands `selectionText` only: softer and coloured tones are too close to it.
    readonly property color selection: contrast ? Session.contrastHighlight : Session.selection
    readonly property color selectionText: contrast ? Session.contrastHighlightText : text
    readonly property color selectionInactive: contrast ? Session.contrastWindow : (dark ? "#464646" : "#dcdcdc")
    readonly property color avatar: contrast ? Session.contrastWindow : (dark ? "#3c3c3c" : "#e0e0e0")
    readonly property color titleButton: contrast ? Session.contrastWindow : (dark ? "#4a4a4a" : "#dadada")

    readonly property color positive: contrast ? Session.contrastWindowText : (dark ? "#55d976" : "#207a37")
    readonly property color warning: contrast ? Session.contrastWindowText : (dark ? "#ffde33" : "#685200")
    readonly property color negative: contrast ? Session.contrastWindowText : (dark ? "#ff7577" : "#7d1b1e")
    readonly property color danger: contrast ? Session.contrastHighlight : (dark ? "#a3262a" : "#a3262a")

    // The numbers of a changed line are `textSoft`: `muted` is too close to these grounds.
    readonly property color diffAdd: contrast ? Session.contrastWindow : (dark ? "#1c3524" : "#e2f4e5")
    readonly property color diffAddGutter: contrast ? Session.contrastWindow : (dark ? "#234a2f" : "#c9e9cf")
    readonly property color diffDelete: contrast ? Session.contrastWindow : (dark ? "#3f2324" : "#fbe6e6")
    readonly property color diffDeleteGutter: contrast ? Session.contrastWindow : (dark ? "#592c2e" : "#f3cfd0")

    readonly property color codeKeyword: contrast ? Session.contrastWindowText : (dark ? "#d0a8ff" : "#7630a8")
    readonly property color codeString: contrast ? Session.contrastWindowText : (dark ? "#f0c078" : "#7f4600")
    readonly property color codeNumber: contrast ? Session.contrastWindowText : (dark ? "#8fd3c8" : "#00625a")
    readonly property color codeType: contrast ? Session.contrastWindowText : (dark ? "#8cc8ff" : "#0a5a9e")
    readonly property color codeComment: contrast ? Session.contrastWindowText : (dark ? "#b4b4b4" : "#5c5c5c")

    readonly property color scrim: contrast ? none : dark ? Qt.rgba(0, 0, 0, 0.50) : Qt.rgba(36 / 255, 36 / 255, 36 / 255, 0.30)
    readonly property color none: "transparent"

    // Laid over whatever is underneath. In a contrast theme a control shows these states with a frame instead.
    readonly property real hoverOpacity: contrast ? 0 : dark ? 0.07 : 0.06
    readonly property real pressOpacity: contrast ? 0 : dark ? 0.11 : 0.10
    readonly property color hover: Qt.rgba(text.r, text.g, text.b, hoverOpacity)
    readonly property color press: Qt.rgba(text.r, text.g, text.b, pressOpacity)
    // Closing a window on Windows, as every program there has it.
    readonly property color captionClose: contrast ? Session.contrastHighlight : "#c42b1c"
    readonly property color captionCloseOn: contrast ? Session.contrastHighlightText : "#ffffff"

    // --- Text size -----------------------------------------------------------------------------------

    readonly property real textScaleMin: 0.9
    readonly property real textScaleMax: 2.0

    // Type, and the height of everything that holds a line of it. Spaces, corners and lines stay as they are.
    function scaled(px: real): int {
        return Math.round(px * textScale)
    }

    // Half pixels, so that lines add up at every size.
    function scaledLine(px: real): real {
        return Math.round(px * textScale * 2) / 2
    }

    // What takes a click never shrinks with small text.
    function scaledTarget(px: real): int {
        return Math.max(px, scaled(px))
    }

    // Keys are written "Ctrl+Shift+P" everywhere; a Mac shows its own signs in its own order.
    function shownKeys(keys: string): string {
        if (Session.system !== "macos" || keys.length === 0)
            return keys
        // The last part can be "+" itself.
        const plus = keys.endsWith("++")
        const parts = (plus ? keys.slice(0, -2) : keys).split("+")
        const last = plus ? "+" : parts.pop()
        const signs = [["Meta", "\u2303"], ["Alt", "\u2325"], ["Shift", "\u21e7"], ["Ctrl", "\u2318"]]
        const names = { "Backspace": "\u232b", "Enter": "\u21a9", "Esc": "\u238b" }
        return signs.filter(sign => parts.includes(sign[0])).map(sign => sign[1]).join("") + (names[last] ?? last)
    }

    // --- Type (§2.2) ---------------------------------------------------------------------------------

    readonly property FontLoader sansFont: FontLoader { source: "../resources/fonts/UbuntuSans-Variable.ttf" }
    readonly property FontLoader sansItalicFont: FontLoader { source: "../resources/fonts/UbuntuSans-Italic-Variable.ttf" }
    readonly property FontLoader monoFont: FontLoader { source: "../resources/fonts/UbuntuSansMono-Variable.ttf" }
    readonly property FontLoader monoItalicFont: FontLoader { source: "../resources/fonts/UbuntuSansMono-Italic-Variable.ttf" }

    readonly property string fontFamily: sansFont.name
    readonly property string monoFontFamily: monoFont.name

    readonly property int textXs: scaled(11)
    readonly property real textXsLine: scaledLine(18)
    readonly property int textSm: scaled(12)
    readonly property real textSmLine: scaledLine(17)
    readonly property int textMd: scaled(13)
    readonly property real textMdLine: scaledLine(18)
    readonly property int textBase: scaled(14)
    readonly property real textBaseLine: scaledLine(20)
    readonly property int textHeading: scaled(16)
    readonly property real textHeadingLine: scaledLine(20)
    readonly property int textXl: scaled(18)
    readonly property real textXlLine: scaledLine(24)
    readonly property int title: scaled(20)
    readonly property real titleLine: scaledLine(26)
    readonly property int titleLg: scaled(22)
    readonly property real titleLgLine: scaledLine(28)
    readonly property int display: scaled(26)
    readonly property real displayLine: scaledLine(32)
    readonly property int mono: scaled(13)
    readonly property real monoLine: scaledLine(22)

    readonly property int weightRegular: Font.Normal
    readonly property int weightMedium: Font.Medium
    readonly property int weightSemiBold: Font.DemiBold

    // --- Space, corners, sizes (§2.3) ----------------------------------------------------------------

    readonly property int space2: 2
    readonly property int space4: 4
    readonly property int space6: 6
    readonly property int space8: 8
    readonly property int space10: 10
    readonly property int space12: 12
    readonly property int space14: 14
    readonly property int space16: 16
    readonly property int space18: 18
    readonly property int space20: 20
    readonly property int space24: 24
    readonly property int space32: 32
    readonly property int space40: 40

    readonly property int radiusSmall: 4
    readonly property int radiusControl: 6
    readonly property int radiusCard: 8
    readonly property int radiusFloating: 10
    readonly property int radiusLarge: 12
    readonly property int radiusTile: 14

    readonly property int windowWidth: 1280
    readonly property int windowHeight: 800
    readonly property int windowMinWidth: 960
    readonly property int windowMinHeight: 660
    readonly property int titleArea: scaledTarget(44)
    readonly property int toolbarHeight: scaledTarget(52)
    readonly property int toolbarRepository: 280
    readonly property int toolbarWorktree: 230
    readonly property int toolbarBranch: 230
    readonly property int toolbarSync: 275
    readonly property int sidebarWidth: 280
    readonly property int sidebarMin: 220
    readonly property int sidebarMax: 600
    readonly property int fileListWidth: 250
    readonly property int tabHeight: scaledTarget(36)
    readonly property int tabUnderline: 2
    readonly property int rowFile: scaledTarget(30)
    readonly property int rowList: scaledTarget(34)
    readonly property int rowPull: scaledTarget(54)
    readonly property int rowCommit: scaledTarget(58)
    readonly property int rowWorktree: scaledTarget(50)
    readonly property int rowDiff: scaledTarget(22)
    readonly property int diffNumberColumn: scaled(44)
    readonly property int diffChoiceColumn: scaledTarget(20)
    readonly property int diffSignColumn: scaled(24)
    readonly property int control: scaledTarget(32)
    readonly property int controlSm: scaledTarget(28)
    readonly property int controlLg: scaledTarget(36)
    readonly property int iconButton: scaledTarget(28)
    readonly property int iconButtonTarget: scaledTarget(32)
    readonly property int checkBox: scaledTarget(16)
    readonly property int icon: scaledTarget(16)
    readonly property int iconToolbar: scaledTarget(18)
    readonly property int diffHeader: scaledTarget(41)
    readonly property int dialogHeader: scaledTarget(52)
    readonly property int dialogNarrow: 480
    readonly property int dialogMiddle: 540
    readonly property int dialogWide: 600
    readonly property int dialogSettings: 780
    readonly property int focusRing: 2

    // --- Motion and height (§2.4) --------------------------------------------------------------------

    readonly property int durationFast: reduceMotion ? 0 : 100
    readonly property int durationNormal: reduceMotion ? 0 : 150
    readonly property int durationSlow: reduceMotion ? 0 : 200
    readonly property int easingIn: Easing.OutCubic
    readonly property int easingOut: Easing.InCubic

    readonly property int shadowPopupOffset: 8
    readonly property int shadowPopupBlur: 24
    readonly property color shadowPopupColor: contrast ? none : dark ? Qt.rgba(0, 0, 0, 0.40) : Qt.rgba(0, 0, 0, 0.15)
    readonly property int shadowDialogOffset: 16
    readonly property int shadowDialogBlur: 48
    readonly property color shadowDialogColor: contrast ? none : dark ? Qt.rgba(0, 0, 0, 0.45) : Qt.rgba(0, 0, 0, 0.17)

    // --- Parts of single controls, from the drawings ---------------------------------------------------

    readonly property int borderWidth: 1
    // A contrast theme has no fills that tell a control from its ring, so the gap is wider there.
    readonly property int focusRingGap: contrast ? 2 : 1
    // Without a shadow, what floats has a stronger frame.
    readonly property int floatingFrame: contrast ? 2 : borderWidth

    readonly property int iconSmall: scaledTarget(14)
    readonly property int avatarSize: scaledTarget(28)
    readonly property int avatarSmall: scaledTarget(18)
    readonly property int avatarLarge: scaledTarget(36)
    // Of the circle's height.
    readonly property real avatarText: 0.38
    readonly property int switchWidth: scaledTarget(36)
    readonly property int switchHeight: scaledTarget(20)
    readonly property int switchKnob: scaledTarget(14)
    readonly property int radioDot: scaledTarget(6)
    readonly property int choiceCardHeight: scaledTarget(40)
    readonly property int fieldWidth: 240
    readonly property int fieldLines: 4
    readonly property int buttonMinWidth: 64
    readonly property real splitLineOpacity: contrast ? 1 : 0.35
    readonly property int menuWidth: 210
    readonly property int menuPadding: 6
    readonly property int menuRow: scaledTarget(32)
    readonly property int listLongest: 320
    readonly property int bannerHeight: scaledTarget(40)
    readonly property int progressHeight: 4
    // Of the bar, while nobody knows how much there is to do.
    readonly property real progressPart: 0.3
    readonly property int progressTurn: 1400
    readonly property int spinnerTurn: 900
    readonly property int splitZone: 6
    readonly property int splitStep: 10
    readonly property int scrollBarWidth: 10
    readonly property int scrollHandle: 4
    readonly property int scrollHandleWide: 6
    readonly property int scrollHandleShortest: 32
    readonly property int tooltipDelay: 600
    readonly property int tooltipWidth: 360
    // How wide an explanation makes what it explains; beyond that it wraps.
    readonly property int noteWidth: 360
    readonly property int dialogMargin: 24
    readonly property int foldoutWidth: 400
    readonly property int foldoutHeight: 560
    readonly property int toolbarArrow: scaledTarget(38)
    readonly property int dropLine: 2
    readonly property int dropScrollPause: 80
    // How long something is held over a button until what it opens comes.
    readonly property int dragOpenPause: 300
    // How long letters typed in a list belong to one word.
    readonly property int typingPause: 1000
    readonly property int titleCircle: scaledTarget(24)
    readonly property int captionWidth: 46
    // Where the Mac's own window buttons stand.
    readonly property int macButtons: 78
    readonly property int toolbarProgress: 2
    // How narrow and how wide a part of the toolbar gets.
    readonly property int toolbarPartMin: 180
    readonly property int toolbarPartMax: 480
    // Where a window without the system's frame is taken hold of to resize it: along an edge, and along both edges at a corner.
    readonly property int resizeBand: 5
    readonly property int resizeCorner: 14
    readonly property int settingWidth: 200
    readonly property int settingsHeight: 560
    readonly property int previewWidth: 900
    readonly property int previewHeight: 440
    readonly property int editorsHeight: 220
    readonly property int shortcutsHeight: 440
}
