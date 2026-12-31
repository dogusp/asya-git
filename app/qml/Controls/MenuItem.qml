import QtQuick
import QtQuick.Templates as T
import AsyaForGit

// One entry of a menu. A name from a repository goes in `subject`, after `text`: Qt makes an Alt key out of an "&" in `text`.
T.MenuItem {
    id: control

    property string subject
    property string glyph
    property string keys
    // Why it can't be chosen, under its words.
    property string reason
    property bool danger: false
    // One of several, or on and off: keeps room for the mark. Who has the state sets `marked`.
    property bool markable: false
    property bool marked: false

    // `negative` is too close to the ground under the pointer.
    readonly property color ink: !enabled ? Theme.faint : danger && !highlighted && !down ? Theme.negative : Theme.text

    implicitWidth: implicitContentWidth + leftPadding + rightPadding
    implicitHeight: visible ? Math.max(Theme.menuRow, implicitContentHeight + topPadding + bottomPadding) : 0
    horizontalPadding: Theme.space10
    verticalPadding: Theme.space4
    hoverEnabled: enabled && ((menu as Menu)?.pointerMoved ?? true)
    font.family: Theme.fontFamily
    font.pixelSize: Theme.textBase

    contentItem: Item {
        // From the words themselves: their widths come from here.
        readonly property real needed: Math.ceil(verb.implicitWidth) + (name.text.length > 0 ? line.spacing + Math.ceil(name.implicitWidth) : 0)
        readonly property bool explained: !control.enabled && control.reason.length > 0

        implicitWidth: words.x + Math.max(needed, explained ? Math.min(Theme.noteWidth, Math.ceil(why.implicitWidth)) : 0) + (end.width > 0 ? Theme.space24 + end.width : 0)
        implicitHeight: words.implicitHeight

        Icon {
            objectName: "menuMark"
            anchors.verticalCenter: parent.verticalCenter
            glyph: control.markable ? (control.marked ? "check" : "") : control.glyph
            color: control.markable || control.danger ? control.ink : control.enabled ? Theme.muted : Theme.faint
        }
        Column {
            id: words

            x: control.markable || control.glyph.length > 0 ? Theme.icon + Theme.space10 : 0
            anchors.verticalCenter: parent.verticalCenter
            width: parent.width - x - (end.width > 0 ? Theme.space12 + end.width : 0)

            Row {
                id: line

                spacing: Theme.space4

                Text {
                    id: verb

                    objectName: "menuText"
                    width: Math.min(Math.ceil(implicitWidth), words.width)
                    text: control.text
                    textFormat: Text.PlainText
                    font: control.font
                    color: control.ink
                    elide: Text.ElideRight
                }
                Text {
                    id: name

                    objectName: "menuSubject"
                    visible: text.length > 0
                    width: Math.min(Math.ceil(implicitWidth), Math.max(0, words.width - verb.width - line.spacing))
                    text: control.subject
                    textFormat: Text.PlainText
                    font.family: control.font.family
                    font.pixelSize: control.font.pixelSize
                    font.weight: Theme.weightSemiBold
                    color: control.ink
                    elide: Text.ElideMiddle
                }
            }
            Label {
                id: why

                width: parent.width
                visible: !control.enabled && text.length > 0
                textStyle: Label.Sm
                text: control.reason
                wrapMode: Text.Wrap
                // It explains, so it is not as pale as what it explains.
                color: Theme.muted
                Accessible.ignored: true
            }
        }
        Item {
            id: end

            anchors { right: parent.right; verticalCenter: parent.verticalCenter }
            width: control.subMenu ? further.width : hint.keys.length > 0 ? hint.width : 0

            KeyHint {
                id: hint

                anchors.centerIn: parent
                keys: control.subMenu ? "" : control.keys
            }
            Icon {
                id: further

                objectName: "menuArrow"
                anchors.centerIn: parent
                glyph: control.subMenu ? "chevron-right" : ""
                size: Theme.iconSmall
            }
        }
    }

    background: Rectangle {
        radius: Theme.radiusControl
        color: Theme.none

        PressFill {
            hovered: control.enabled && control.highlighted
            pressed: control.down
            radius: parent.radius
        }
        FocusRing {
            shown: control.visualFocus
            inside: true
        }
    }

    // Connected before the handler of whoever uses it: the menu is gone and the keyboard is back before anything happens.
    onTriggered: if (!subMenu) (menu as Menu)?.finish()

    Accessible.role: Accessible.MenuItem
    Accessible.name: subject.length > 0 ? text + " " + subject : text
    Accessible.description: [enabled ? "" : reason, Theme.shownKeys(keys)].filter(part => part.length > 0).join(", ")
    Accessible.checkable: markable
    Accessible.checked: marked
    Accessible.expandable: subMenu !== null
    Accessible.onPressAction: control.click()
}
