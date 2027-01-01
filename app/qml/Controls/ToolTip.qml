import QtQuick
import QtQuick.Templates as T
import AsyaForGit

// What a control does, under it, after a moment. Bind `wanted` to hover and keyboard focus. `Esc` puts it away while the pointer
// stays; in a dialog or menu that key closes the whole of it, so there it is left alone.
T.ToolTip {
    id: control

    property string keys
    property bool wanted: false
    property bool dismissed: false

    onWantedChanged: if (!wanted) dismissed = false
    visible: wanted && !dismissed && text.length > 0

    delay: Theme.tooltipDelay
    timeout: -1
    closePolicy: T.Popup.NoAutoClose
    popupType: T.Popup.Item
    margins: Theme.space8
    horizontalPadding: Theme.space10
    verticalPadding: Theme.space6
    x: parent ? Math.round((parent.width - width) / 2) : 0
    y: parent ? parent.height + Theme.space6 : 0
    implicitWidth: Math.min(Theme.tooltipWidth, implicitContentWidth + leftPadding + rightPadding)
    implicitHeight: implicitContentHeight + topPadding + bottomPadding

    contentItem: Row {
        spacing: Theme.space8

        Label {
            objectName: "toolTipText"
            width: Math.min(Math.ceil(implicitWidth), Theme.tooltipWidth - 2 * Theme.space10 - (hint.visible ? hint.width + Theme.space8 : 0))
            textStyle: Label.Md
            text: control.text
            wrapMode: Text.Wrap
            // Over a disabled control it is disabled too, and still to be read.
            color: Theme.text
            // The control says it already.
            Accessible.ignored: true
        }
        KeyHint {
            id: hint

            anchors.verticalCenter: parent.verticalCenter
            keys: control.keys
        }
    }
    background: FloatingSurface { radius: Theme.radiusControl }

    function isInPopup(): bool {
        const overlay = parent?.T.Overlay.overlay ?? null
        for (let one = parent; one; one = one.parent) {
            if (one === overlay)
                return true
        }
        return false
    }

    readonly property Shortcut escapeKey: Shortcut {
        sequence: "Esc"
        enabled: control.visible && !control.isInPopup()
        onActivated: control.dismissed = true
    }
}
