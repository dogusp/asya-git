import QtQuick
import AsyaForGit

// Something runs: a turning circle, and always the words that name what is waited for.
Row {
    id: spinner

    required property string text
    property bool running: true
    property real maximumWidth: 0
    property alias tone: words.tone

    spacing: Theme.space8
    visible: running

    Icon {
        id: circle

        objectName: "spinnerCircle"
        y: Math.round((words.lineHeight - height) / 2)
        glyph: "spinner"
        color: Theme.accent

        RotationAnimator on rotation {
            running: spinner.visible && !Theme.reduceMotion
            from: 0
            to: 360
            duration: Theme.spinnerTurn
            loops: Animation.Infinite
        }
    }
    Label {
        id: words

        objectName: "spinnerText"
        // In a narrow place the owner says how wide it may be.
        width: spinner.maximumWidth > 0 ? Math.min(Math.ceil(implicitWidth), spinner.maximumWidth - circle.width - spinner.spacing) : Math.ceil(implicitWidth)
        text: spinner.text
        elide: Text.ElideRight
    }
}
