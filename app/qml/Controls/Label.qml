import QtQuick
import QtQuick.Templates as T
import AsyaForGit

// Text in one of the styles of docs/DESIGN.md §2.2. Fonts and colours are never set on a Label directly: `textStyle` and `weight`
// choose the font, `tone` the colour.
T.Label {
    id: control

    enum Style { Xs, Sm, Md, Base, Heading, Xl, Title, TitleLg, Display, Mono }
    enum Tone { Normal, Soft, Muted, Accent, AccentOn, Positive, Warning, Negative }

    property int textStyle: Label.Base
    property int tone: Label.Normal
    property int weight: textStyle === Label.Xs || textStyle >= Label.Heading && textStyle <= Label.Display ? Theme.weightSemiBold : Theme.weightRegular

    // A branch or a commit message may look like markup. It is shown as it is written.
    textFormat: Text.PlainText

    font.family: textStyle === Label.Mono ? Theme.monoFontFamily : Theme.fontFamily
    font.weight: weight
    font.pixelSize: {
        switch (textStyle) {
        case Label.Xs: return Theme.textXs
        case Label.Sm: return Theme.textSm
        case Label.Md: return Theme.textMd
        case Label.Heading: return Theme.textHeading
        case Label.Xl: return Theme.textXl
        case Label.Title: return Theme.title
        case Label.TitleLg: return Theme.titleLg
        case Label.Display: return Theme.display
        case Label.Mono: return Theme.mono
        default: return Theme.textBase
        }
    }

    lineHeightMode: Text.FixedHeight
    lineHeight: {
        switch (textStyle) {
        case Label.Xs: return Theme.textXsLine
        case Label.Sm: return Theme.textSmLine
        case Label.Md: return Theme.textMdLine
        case Label.Heading: return Theme.textHeadingLine
        case Label.Xl: return Theme.textXlLine
        case Label.Title: return Theme.titleLine
        case Label.TitleLg: return Theme.titleLgLine
        case Label.Display: return Theme.displayLine
        case Label.Mono: return Theme.monoLine
        default: return Theme.textBaseLine
        }
    }

    color: {
        if (!enabled)
            return Theme.faint
        switch (tone) {
        case Label.Soft: return Theme.textSoft
        case Label.Muted: return Theme.muted
        case Label.Accent: return Theme.accent
        case Label.AccentOn: return Theme.accentOn
        case Label.Positive: return Theme.positive
        case Label.Warning: return Theme.warning
        case Label.Negative: return Theme.negative
        default: return Theme.text
        }
    }
    verticalAlignment: Text.AlignVCenter

    Accessible.role: Accessible.StaticText
    Accessible.name: text
}
