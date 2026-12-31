import QtQuick
import QtQuick.Templates as T
import AsyaForGit

// A box with its words, or without them in a row of a list: `spoken` is its name then, and it takes clicks on 32 px around the box. `checkState` is what it shows: Off, On or Half,
// "some lines of it". It never changes by itself: it asks with `asked(on)`, and who keeps the state sets `checkState`. Half asks for on.
T.AbstractButton {
    id: control

    enum State { Off, On, Half }

    property int checkState: CheckBox.Off
    property string spoken: text
    // Explains the words, on a line under them.
    property string note
    property bool onAccent: false
    // In a row of a ListPane: it never takes the keyboard, which a row that is used again for another file would keep. Space comes to
    // the list, as `toggled`.
    property bool inRow: false

    signal asked(bool on)

    readonly property bool marked: checkState !== CheckBox.Off

    implicitWidth: text.length > 0 ? implicitContentWidth + leftPadding + rightPadding : Theme.iconButtonTarget
    implicitHeight: Math.max(implicitContentHeight, text.length > 0 ? Theme.controlSm : Theme.iconButtonTarget)
    padding: 0
    focusPolicy: inRow ? Qt.NoFocus : Qt.StrongFocus
    hoverEnabled: enabled
    onClicked: asked(checkState !== CheckBox.On)

    contentItem: Item {
        implicitWidth: box.width + (control.text.length > 0 ? Theme.space10 + Math.max(Math.ceil(title.implicitWidth), control.note.length > 0 ? Math.min(Theme.noteWidth, Math.ceil(more.implicitWidth)) : 0) : 0)
        implicitHeight: words.visible ? words.implicitHeight : box.height

        Rectangle {
            id: box

            objectName: "checkBox"
            x: words.visible ? 0 : Math.round((parent.width - width) / 2)
            y: words.visible ? Math.round((title.lineHeight - height) / 2) + words.y : Math.round((parent.height - height) / 2)
            width: Theme.checkBox
            height: Theme.checkBox
            radius: Theme.radiusSmall
            color: !control.marked ? Theme.none : !control.enabled ? Theme.selectionInactive : control.onAccent ? Theme.accentFill : Theme.controlOn
            border.width: control.marked && control.enabled && !control.onAccent ? 0 : Theme.borderWidth
            border.color: !control.enabled ? Theme.faint : control.onAccent ? Theme.accentOn : Theme.borderStrong

            PressFill {
                hovered: control.enabled && control.hovered
                pressed: control.down
                radius: parent.radius
                frame: control.marked ? Theme.accentOn : Theme.accentFill
            }
            Icon {
                objectName: "checkMark"
                anchors.centerIn: parent
                size: Theme.iconSmall
                glyph: control.checkState === CheckBox.On ? "check" : control.checkState === CheckBox.Half ? "minus" : ""
                color: control.enabled ? Theme.accentOn : Theme.faint
            }
            FocusRing {
                shown: control.visualFocus
                targetRadius: Theme.radiusSmall
                onAccent: false
                border.color: control.onAccent ? Theme.accentOn : Theme.accent
            }
        }

        Column {
            id: words

            anchors { left: box.right; leftMargin: Theme.space10; right: parent.right; verticalCenter: parent.verticalCenter }
            visible: control.text.length > 0

            Label {
                id: title

                objectName: "checkTitle"
                width: parent.width
                text: control.text
                wrapMode: Text.Wrap
                Accessible.ignored: true
            }
            Label {
                id: more

                width: parent.width
                visible: text.length > 0
                textStyle: Label.Md
                tone: Label.Muted
                text: control.note
                wrapMode: Text.Wrap
                Accessible.ignored: true
            }
        }
    }

    Accessible.role: Accessible.CheckBox
    Accessible.name: spoken
    Accessible.description: note
    Accessible.checkable: true
    Accessible.checked: checkState === CheckBox.On
    Accessible.checkStateMixed: checkState === CheckBox.Half
    Accessible.onToggleAction: control.click()
    Accessible.onPressAction: control.click()
}
