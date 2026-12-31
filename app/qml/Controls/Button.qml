pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Templates as T
import AsyaForGit

// A button with words. `kind` is Ordinary, Primary (the one thing to do next) or Danger (it deletes).
//
// A name from a repository goes in `subject`, shown in bold after `text` ("Commit 3 files to" "main"): Qt makes an Alt key out of
// an "&" in `text`, so a branch called "R&D" would press this button by Alt+D.
T.Button {
    id: control

    enum Kind { Ordinary, Primary, Danger }

    property int kind: Button.Ordinary
    property string subject
    property string glyph
    // 28 high instead of 32, inside rows.
    property bool small: false
    // Why it can't be pressed. Read out with the name, since a disabled button has no other way to say it.
    property string reason
    // As it is shown, "Ctrl+P".
    property string keys
    // Corners that meet a neighbour are square (SplitButton).
    property bool joinedLeft: false
    property bool joinedRight: false

    readonly property bool filled: kind !== Button.Ordinary
    readonly property color ink: !enabled ? Theme.faint : filled ? Theme.accentOn : Theme.text

    implicitWidth: Math.max(Theme.buttonMinWidth, implicitContentWidth + leftPadding + rightPadding)
    implicitHeight: small ? Theme.controlSm : Theme.control
    horizontalPadding: small ? Theme.space12 : Theme.space16
    verticalPadding: 0
    spacing: Theme.space8
    focusPolicy: Qt.StrongFocus
    // Off as well: the pointer finds out why.
    hoverEnabled: true
    font.family: Theme.fontFamily
    font.pixelSize: small ? Theme.textMd : Theme.textBase
    font.weight: Theme.weightMedium

    contentItem: Item {
        // From the words themselves: the row is as wide as its texts, whose widths come from here.
        implicitWidth: (picture.known ? picture.width + control.spacing : 0) + Math.ceil(verb.implicitWidth)
                       + (name.text.length > 0 ? Theme.space4 + Math.ceil(name.implicitWidth) : 0)
        implicitHeight: words.implicitHeight

        Row {
            id: words

            readonly property real room: parent.width - (picture.known ? picture.width + spacing : 0)

            anchors.centerIn: parent
            spacing: control.spacing

            Icon {
                id: picture

                anchors.verticalCenter: parent.verticalCenter
                glyph: control.glyph
                color: control.ink
            }
            Row {
                spacing: Theme.space4

                Text {
                    id: verb

                    objectName: "buttonText"
                    width: Math.min(Math.ceil(implicitWidth), words.room)
                    text: control.text
                    textFormat: Text.PlainText
                    font: control.font
                    color: control.ink
                    elide: Text.ElideRight
                }
                Text {
                    id: name

                    objectName: "buttonSubject"
                    visible: text.length > 0
                    width: Math.min(Math.ceil(implicitWidth), Math.max(0, words.room - verb.width - parent.spacing))
                    text: control.subject
                    textFormat: Text.PlainText
                    font.family: control.font.family
                    font.pixelSize: control.font.pixelSize
                    font.weight: Font.Bold
                    color: control.ink
                    elide: Text.ElideMiddle
                }
            }
        }
    }

    background: Rectangle {
        objectName: "buttonFill"
        radius: Theme.radiusControl
        topLeftRadius: control.joinedLeft ? 0 : radius
        bottomLeftRadius: topLeftRadius
        topRightRadius: control.joinedRight ? 0 : radius
        bottomRightRadius: topRightRadius
        color: !control.enabled ? (control.filled ? Theme.selectionInactive : Theme.none)
             : control.kind === Button.Danger ? Theme.danger
             : control.kind === Button.Primary ? (control.down ? Theme.accentFillPress : control.hovered ? Theme.accentFillHover : Theme.accentFill)
             : Theme.raised
        border.width: control.filled && !Theme.contrast ? 0 : Theme.borderWidth
        border.color: control.enabled ? Theme.borderStrong : Theme.contrast ? Theme.faint : Theme.border

        PressFill {
            // Primary has fills of its own for these.
            hovered: control.enabled && control.hovered && (control.kind !== Button.Primary || Theme.contrast)
            frame: control.filled ? Theme.accentOn : Theme.accentFill
            pressed: control.down && (control.kind !== Button.Primary || Theme.contrast)
            radius: parent.radius
            topLeftRadius: parent.topLeftRadius
            bottomLeftRadius: parent.bottomLeftRadius
            topRightRadius: parent.topRightRadius
            bottomRightRadius: parent.bottomRightRadius
        }
        FocusRing { shown: control.visualFocus }
    }

    Loader {
        active: !control.enabled && control.hovered && control.reason.length > 0
        sourceComponent: ToolTip {
            parent: control
            text: control.reason
            wanted: true
        }
    }

    Keys.onPressed: (event) => {
        if (event.key !== Qt.Key_Return && event.key !== Qt.Key_Enter)
            return
        event.accepted = true
        // One press of a held key counts once.
        if (!event.isAutoRepeat)
            click()
    }

    Accessible.role: Accessible.Button
    Accessible.name: subject.length > 0 ? text + " " + subject : text
    Accessible.description: [enabled ? "" : reason, Theme.shownKeys(keys)].filter(part => part.length > 0).join(", ")
    Accessible.onPressAction: control.click()
}
