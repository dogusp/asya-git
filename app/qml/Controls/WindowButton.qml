import QtQuick
import QtQuick.Templates as T
import AsyaForGit

// Minimise, maximise or close: a circle on Linux, as wide and high as every program's on Windows.
T.Button {
    id: control

    required property string glyph
    property bool closes: false
    readonly property bool caption: Session.system === "windows"
    // Windows 11 has the pointer over the maximise button itself, for its snap layouts, and tells how it is.
    property bool systemOver: false
    property bool systemDown: false
    readonly property bool lit: hovered || systemOver
    readonly property bool held: down || systemDown
    readonly property bool red: caption && closes && (lit || held)

    implicitWidth: caption ? Theme.captionWidth : Theme.titleCircle + Theme.space4
    implicitHeight: caption ? Theme.titleArea - Theme.borderWidth : Theme.titleArea
    padding: 0
    leftInset: caption ? 0 : Theme.space2
    rightInset: leftInset
    topInset: caption ? 0 : Math.round((height - Theme.titleCircle) / 2)
    bottomInset: topInset
    focusPolicy: Qt.TabFocus
    hoverEnabled: enabled

    contentItem: Item {
        Icon {
            anchors.centerIn: parent
            glyph: control.glyph
            size: Theme.iconSmall
            color: control.red ? Theme.captionCloseOn : Theme.text
        }
    }
    background: Rectangle {
        objectName: "windowButtonFill"
        radius: control.caption ? 0 : height / 2
        color: control.red ? Theme.captionClose : control.caption ? Theme.none : Theme.titleButton
        border.width: !control.caption && (Theme.contrast || Theme.highContrast) ? Theme.borderWidth : 0
        border.color: Theme.borderStrong

        PressFill {
            hovered: control.lit && !control.red
            pressed: control.held && !control.red
            radius: parent.radius
        }
        FocusRing {
            shown: control.visualFocus
            inside: control.caption
            targetRadius: parent.radius
        }
    }

    ToolTip {
        text: control.text
        wanted: (control.hovered || control.visualFocus) && !control.down
    }

    Keys.onPressed: (event) => {
        if (event.key !== Qt.Key_Return && event.key !== Qt.Key_Enter)
            return
        event.accepted = true
        if (!event.isAutoRepeat)
            click()
    }

    Accessible.role: Accessible.Button
    Accessible.name: text
    Accessible.onPressAction: control.click()
}
