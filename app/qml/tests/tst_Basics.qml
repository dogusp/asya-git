import QtQuick
import QtTest
import AsyaForGit

TestCase {
    id: testCase

    name: "Basics"
    width: 400
    height: 300
    visible: true
    when: windowShown

    function cleanup() { Session.reset() }

    Component { id: iconMaker; Icon {} }
    Component { id: labelMaker; Label {} }
    Component { id: pillMaker; Pill {} }
    Component { id: avatarMaker; Avatar {} }
    Component { id: markMaker; StateMark {} }
    Component { id: hintMaker; KeyHint {} }
    Component {
        id: ringMaker

        Rectangle {
            property alias ring: ring

            width: 40
            height: 20

            FocusRing { id: ring }
        }
    }

    function make(maker, properties) {
        const item = createTemporaryObject(maker, testCase, properties ?? {})
        verify(item)
        return item
    }

    function test_every_icon_loads() {
        const icon = make(iconMaker)
        for (const name of icon.shipped) {
            icon.glyph = name
            verify(icon.visible, name)
            tryCompare(icon, "status", Image.Ready, 5000, name)
        }
    }

    function test_only_our_icons_load_data() {
        return [{ tag: "unknown", glyph: "no-such" }, { tag: "path", glyph: "../fonts/x" }, { tag: "address", glyph: "https://example.invalid/x" }, { tag: "none", glyph: "" }]
    }
    function test_only_our_icons_load(data) {
        const icon = make(iconMaker, { glyph: "check" })
        icon.glyph = data.glyph
        verify(!icon.visible)
        // An IconImage keeps what it has when it is given nothing.
        verify(String(icon.source).endsWith("/resources/icons/check.svg"), icon.source)
    }

    function test_an_icon_is_silent_and_grows_with_text() {
        const icon = make(iconMaker, { glyph: "check" })
        verify(icon.Accessible.ignored)
        compare(icon.width, 16)
        Session.textScale = 2.0
        compare([icon.width, icon.sourceSize.width], [32, 32])
    }

    function test_text_from_a_repository_is_never_markup() {
        const label = make(labelMaker, { text: "<img src='https://example.invalid/x'><b>bold</b>" })
        compare(label.textFormat, Text.PlainText)
        compare(label.Accessible.name, label.text)
        verify(label.implicitWidth > 200, "the marks are drawn too")
    }

    function test_the_styles_of_a_label_data() {
        return [{ tag: "Xs", style: Label.Xs, size: 11, line: 18, weight: Font.DemiBold }, { tag: "Sm", style: Label.Sm, size: 12, line: 17, weight: Font.Normal },
                { tag: "Md", style: Label.Md, size: 13, line: 18, weight: Font.Normal }, { tag: "Base", style: Label.Base, size: 14, line: 20, weight: Font.Normal },
                { tag: "Heading", style: Label.Heading, size: 16, line: 20, weight: Font.DemiBold }, { tag: "Xl", style: Label.Xl, size: 18, line: 24, weight: Font.DemiBold },
                { tag: "Title", style: Label.Title, size: 20, line: 26, weight: Font.DemiBold }, { tag: "TitleLg", style: Label.TitleLg, size: 22, line: 28, weight: Font.DemiBold },
                { tag: "Display", style: Label.Display, size: 26, line: 32, weight: Font.DemiBold }, { tag: "Mono", style: Label.Mono, size: 13, line: 22, weight: Font.Normal }]
    }
    function test_the_styles_of_a_label(data) {
        const label = make(labelMaker, { text: "main", textStyle: data.style })
        compare([label.font.pixelSize, label.lineHeight, label.font.weight], [data.size, data.line, data.weight])
        compare(label.font.family, data.style === Label.Mono ? Theme.monoFontFamily : Theme.fontFamily)
        Session.textScale = 2.0
        compare([label.font.pixelSize, label.lineHeight], [2 * data.size, 2 * data.line])
    }

    function test_the_tones_of_a_label() {
        const label = make(labelMaker, { text: "main" })
        for (const pair of [[Label.Normal, Theme.text], [Label.Soft, Theme.textSoft], [Label.Muted, Theme.muted], [Label.Accent, Theme.accent],
                            [Label.AccentOn, Theme.accentOn], [Label.Positive, Theme.positive], [Label.Warning, Theme.warning], [Label.Negative, Theme.negative]]) {
            label.tone = pair[0]
            verify(Qt.colorEqual(label.color, pair[1]), pair[0])
        }
        label.enabled = false
        verify(Qt.colorEqual(label.color, Theme.faint))
    }

    function test_the_focus_ring() {
        const ring = make(ringMaker).ring
        verify(!ring.visible)
        ring.shown = true
        verify(ring.visible)
        compare([ring.width, ring.height, ring.border.width], [46, 26, 2])
        ring.inside = true
        compare(ring.width, 40)
        ring.onAccent = true
        compare(ring.width, 36)
        verify(Qt.colorEqual(ring.border.color, Theme.accentOn))
        verify(ring.Accessible.ignored)
    }

    function test_a_pill() {
        const pill = make(pillMaker, { text: "4", glyph: "arrow-up", spoken: "4 commits to push" })
        compare(pill.implicitHeight, 18)
        compare(pill.Accessible.name, "4 commits to push")
        compare(pill.border.width, 0)
        Session.contrastTheme = true
        compare(pill.border.width, 1)
    }

    function test_initials_data() {
        return [{ tag: "two", person: "Alex Moreau", initials: "AM" }, { tag: "one", person: "alex", initials: "A" }, { tag: "three", person: "Ana de Souza", initials: "AS" },
                { tag: "nobody", person: "  ", initials: "?" }, { tag: "beyond the first plane", person: "\u{1d49c}lex", initials: "\u{1d49c}" }]
    }
    function test_initials(data) {
        const avatar = make(avatarMaker, { person: data.person, decorative: false })
        compare(avatar.initials, data.initials)
        compare(avatar.Accessible.name, data.person)
        compare(avatar.Accessible.role, Accessible.Graphic)
        verify(findChild(avatar, "initials").visible)
    }
    function test_a_picture_is_asked_only_of_our_provider() {
        const avatar = make(avatarMaker, { person: "Alex" })
        compare(String(findChild(avatar, "picture").source), "")
        ignoreWarning(/image provider|avatar/i)
        avatar.picture = "https://example.invalid/x.png"
        const source = String(findChild(avatar, "picture").source)
        verify(source.startsWith("image://avatar/"), source)
        tryCompare(findChild(avatar, "picture"), "status", Image.Error)
        verify(findChild(avatar, "initials").visible, "without a picture the initials stay")
    }

    function test_states_of_files_have_a_sign_and_a_name_data() {
        return ["modified", "added", "deleted", "renamed", "conflicted"].map(change => ({ tag: change, change: change }))
    }
    function test_states_of_files_have_a_sign_and_a_name(data) {
        const mark = make(markMaker, { change: data.change })
        compare(mark.glyph, "state-" + data.change)
        verify(mark.known)
        compare(mark.Accessible.name.toLowerCase(), data.change)
        verify(!mark.Accessible.ignored)
        mark.onAccent = true
        verify(Qt.colorEqual(mark.color, Theme.accentOn))
    }
    function test_an_unknown_state_shows_nothing() {
        const mark = make(markMaker, { change: "constructor" })
        verify(!mark.visible)
        verify(mark.Accessible.ignored)
    }

    function test_a_key_hint() {
        const hint = make(hintMaker, { keys: "Ctrl+P" })
        verify(hint.visible)
        hint.keys = ""
        verify(!hint.visible)
    }
}
