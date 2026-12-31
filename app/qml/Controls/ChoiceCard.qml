import QtQuick
import QtQuick.Templates as T
import AsyaForGit

// One of a few choices, each a card with a circle. ChoiceGroup makes them and has the arrow keys.
T.AbstractButton {
    id: control

    // Not `text`, out of which Qt makes an Alt key where a branch name has an "&".
    property string title
    property string note
    property bool chosen: false
    // The words stand in the middle: a row of short choices.
    readonly property bool plain: note.length === 0

    readonly property color ink: !enabled ? Theme.faint : chosen ? Theme.selectionText : Theme.text

    implicitWidth: implicitContentWidth + leftPadding + rightPadding
    implicitHeight: Math.max(Theme.choiceCardHeight, implicitContentHeight + topPadding + bottomPadding)
    horizontalPadding: Theme.space14
    verticalPadding: plain ? Theme.space8 : Theme.space12
    focusPolicy: Qt.StrongFocus
    hoverEnabled: enabled

    contentItem: Item {
        implicitWidth: mark.width + Theme.space12 + Math.max(Math.ceil(heading.implicitWidth), control.plain ? 0 : Math.min(Theme.noteWidth, Math.ceil(more.implicitWidth)))
        implicitHeight: words.implicitHeight

        RadioMark {
            id: mark

            y: Math.round((heading.lineHeight - height) / 2) + words.y
            on: control.chosen
        }
        Column {
            id: words

            anchors { left: mark.right; leftMargin: Theme.space12; right: parent.right; verticalCenter: parent.verticalCenter }
            spacing: Theme.space2

            Label {
                id: heading

                objectName: "cardTitle"
                width: parent.width
                text: control.title
                weight: control.chosen || !control.plain ? Theme.weightSemiBold : Theme.weightRegular
                color: control.ink
                wrapMode: Text.Wrap
                Accessible.ignored: true
            }
            Label {
                id: more

                width: parent.width
                visible: text.length > 0
                textStyle: Label.Md
                text: control.note
                color: !control.enabled ? Theme.faint : control.chosen ? Theme.selectionText : Theme.textSoft
                wrapMode: Text.Wrap
                Accessible.ignored: true
            }
        }
    }

    background: Rectangle {
        radius: Theme.radiusCard
        color: control.chosen && control.enabled ? Theme.selection : Theme.pane
        border.width: Theme.borderWidth
        border.color: !control.enabled ? Theme.border : control.chosen ? Theme.accent : Theme.borderStrong

        PressFill {
            hovered: control.enabled && control.hovered
            pressed: control.down
            radius: parent.radius
            frame: control.chosen ? Theme.accentOn : Theme.accentFill
        }
        FocusRing {
            shown: control.visualFocus
            targetRadius: Theme.radiusCard
        }
    }

    Accessible.role: Accessible.RadioButton
    Accessible.name: title
    Accessible.description: note
    Accessible.checkable: true
    Accessible.checked: chosen
    Accessible.onToggleAction: control.click()
    Accessible.onPressAction: control.click()
}
