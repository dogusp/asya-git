import QtQuick
import QtTest
import AsyaForGit

TestCase {
    name: "Theme"
    when: windowShown

    function cleanup() { Session.reset() }

    function test_every_font_loads() {
        for (const font of [Theme.sansFont, Theme.sansItalicFont, Theme.monoFont, Theme.monoItalicFont])
            tryCompare(font, "status", FontLoader.Ready)
        compare(Theme.fontFamily, "Ubuntu Sans")
        compare(Theme.monoFontFamily, "Ubuntu Sans Mono")
    }

    function test_light_and_dark() {
        verify(Qt.colorEqual(Theme.window, "#ececec"))
        verify(Qt.colorEqual(Theme.accent, "#0062b8"))
        Session.dark = true
        verify(Qt.colorEqual(Theme.window, "#323232"))
        verify(Qt.colorEqual(Theme.accent, "#47b0ff"))
    }

    function test_higher_contrast_makes_lines_and_second_lines_strong() {
        const before = String(Theme.borderStrong)
        Session.highContrast = true
        verify(!Qt.colorEqual(Theme.borderStrong, before))
        verify(Qt.colorEqual(Theme.border, Theme.borderStrong))
        verify(Qt.colorEqual(Theme.muted, Theme.textSoft))
    }

    function test_a_contrast_theme_replaces_every_colour() {
        Session.contrastTheme = true
        const system = [Session.contrastWindow, Session.contrastWindowText, Session.contrastHighlight, Session.contrastHighlightText,
                        Session.contrastHotlight, Session.contrastGrayText]
        for (const token of ["window", "pane", "raised", "border", "borderStrong", "text", "textSoft", "muted", "faint", "accent", "accentHover",
                             "accentFill", "accentFillHover", "accentFillPress", "accentOn", "controlOn", "selection", "selectionText",
                             "selectionInactive", "avatar", "titleButton", "positive", "warning", "negative", "danger", "diffAdd", "diffAddGutter",
                             "diffDelete", "diffDeleteGutter", "codeKeyword", "codeString", "codeNumber", "codeType", "codeComment", "captionClose",
                             "captionCloseOn"])
            verify(system.some(colour => Qt.colorEqual(colour, Theme[token])), token)
        compare(Theme.scrim.a, 0)
        compare(Theme.hover.a, 0)
        compare(Theme.shadowDialogColor.a, 0)
        compare(Theme.floatingFrame, 2)
    }

    function test_text_size_data() {
        return [{ tag: "90 %", scale: 0.9, text: 13, row: 30, button: 32 }, { tag: "100 %", scale: 1.0, text: 14, row: 30, button: 32 },
                { tag: "200 %", scale: 2.0, text: 28, row: 60, button: 64 }]
    }
    function test_text_size(data) {
        Session.textScale = data.scale
        compare(Theme.textBase, data.text)
        compare(Theme.rowFile, data.row)
        verify(Theme.rowDiff >= 22 && Theme.diffChoiceColumn >= 20)
        compare(Theme.control, data.button)
        compare(Theme.space12, 12)
    }

    function test_reduced_motion_makes_movement_instant() {
        compare(Theme.durationNormal, 150)
        Session.reduceMotion = true
        compare([Theme.durationFast, Theme.durationNormal, Theme.durationSlow], [0, 0, 0])
    }

    function test_keys_as_a_mac_shows_them_data() {
        return [{ tag: "one", keys: "Ctrl+P", mac: "\u2318P" }, { tag: "three", keys: "Ctrl+Shift+Alt+A", mac: "\u2325\u21e7\u2318A" },
                { tag: "plus", keys: "Ctrl++", mac: "\u2318+" }, { tag: "named", keys: "Ctrl+Backspace", mac: "\u2318\u232b" },
                { tag: "alone", keys: "F11", mac: "F11" }, { tag: "none", keys: "", mac: "" }]
    }
    function test_keys_as_a_mac_shows_them(data) {
        compare(Theme.shownKeys(data.keys), data.keys)
        Session.system = "macos"
        compare(Theme.shownKeys(data.keys), data.mac)
    }
}
