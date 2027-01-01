import QtQuick
import QtQuick.Templates as T
import AsyaForGit

// Words that do something: "Undo" in a banner, "Details" under an error. `leaves` says that a browser opens.
T.Button {
    id: control

    property bool strong: false
    property bool leaves: false
    property bool small: false
    // The setting of Accessibility; the words are underlined under the pointer in any case.
    property bool underlined: Preferences.values.underlineLinks === 1

    implicitWidth: implicitContentWidth + leftPadding + rightPadding
    implicitHeight: Theme.controlSm
    horizontalPadding: Theme.space4
    verticalPadding: 0
    focusPolicy: Qt.StrongFocus
    hoverEnabled: enabled
    font.family: Theme.fontFamily
    font.pixelSize: small ? Theme.textMd : Theme.textBase
    font.weight: strong ? Theme.weightSemiBold : Theme.weightRegular
    font.underline: underlined || hovered

    contentItem: Text {
        text: control.text
        textFormat: Text.PlainText
        font: control.font
        color: !control.enabled ? Theme.faint : control.hovered || control.down ? Theme.accentHover : Theme.accent
        verticalAlignment: Text.AlignVCenter
        elide: Text.ElideRight
    }

    background: Item {
        FocusRing { shown: control.visualFocus }
    }

    HoverHandler {
        enabled: control.enabled
        cursorShape: Qt.PointingHandCursor
    }

    Keys.onPressed: (event) => {
        if (event.key !== Qt.Key_Return && event.key !== Qt.Key_Enter)
            return
        event.accepted = true
        if (!event.isAutoRepeat)
            click()
    }

    Accessible.role: leaves ? Accessible.Link : Accessible.Button
    Accessible.name: text
    Accessible.description: leaves ? "Opens in your browser" : ""
    Accessible.onPressAction: control.click()
}
