import QtQuick
import AsyaForGit

// What stands under a field: what is wrong with it, or else a word of help. What is wrong is read out as it comes.
Item {
    id: words

    property string note
    property string problem
    readonly property string shown: problem.length > 0 ? problem : note

    signal said(string text)

    onProblemChanged: {
        if (problem.length === 0)
            return
        Accessible.announce(problem)
        said(problem)
    }

    implicitHeight: shown.length > 0 ? line.implicitHeight : 0
    visible: shown.length > 0

    Icon {
        id: mark

        y: Math.round((line.lineHeight - height) / 2)
        size: Theme.iconSmall
        glyph: words.problem.length > 0 ? "warning" : ""
        color: Theme.negative
    }
    Label {
        id: line

        objectName: "fieldWords"
        x: mark.visible ? mark.width + Theme.space6 : 0
        width: parent.width - x
        textStyle: Label.Md
        tone: words.problem.length > 0 ? Label.Negative : Label.Muted
        text: words.shown
        wrapMode: Text.Wrap
        Accessible.ignored: true
    }
    Accessible.role: Accessible.StaticText
    Accessible.name: shown
}
