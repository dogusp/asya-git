import QtQuick
import AsyaForGit

// The line under the toolbar that says what just ended, with the way back. It is read out when it comes and whenever its words change.
Rectangle {
    id: banner

    enum Kind { Done, Info, Warning, Problem }

    property int kind: Banner.Done
    property string text
    // "Undo", "Solve conflicts…"; empty for none.
    property string action
    property bool closable: true

    signal acted()
    signal closed()
    signal said(string text)

    function say() {
        if (!visible || text.length === 0)
            return
        Accessible.announce(text, kind === Banner.Problem ? Accessible.Assertive : Accessible.Polite)
        said(text)
    }
    onTextChanged: Qt.callLater(banner.say)
    onVisibleChanged: Qt.callLater(banner.say)

    implicitWidth: Theme.windowMinWidth
    implicitHeight: Math.max(Theme.bannerHeight, words.implicitHeight + 2 * Theme.space10)
    color: Theme.raised

    Icon {
        id: sign

        anchors { left: parent.left; leftMargin: Theme.space14; verticalCenter: parent.verticalCenter }
        glyph: banner.kind === Banner.Done ? "check" : banner.kind === Banner.Info ? "info" : "warning"
        color: banner.kind === Banner.Done ? Theme.positive : banner.kind === Banner.Info ? Theme.accent
             : banner.kind === Banner.Warning ? Theme.warning : Theme.negative
    }
    Label {
        id: words

        objectName: "bannerText"
        anchors { left: sign.right; leftMargin: Theme.space10; right: ends.left; rightMargin: Theme.space10; verticalCenter: parent.verticalCenter }
        text: banner.text
        wrapMode: Text.Wrap
        Accessible.ignored: true
    }
    Row {
        id: ends

        anchors { right: parent.right; rightMargin: Theme.space10; verticalCenter: parent.verticalCenter }
        spacing: Theme.space6

        LinkButton {
            objectName: "bannerAction"
            anchors.verticalCenter: parent.verticalCenter
            visible: text.length > 0
            strong: true
            text: banner.action
            onClicked: banner.acted()
        }
        IconButton {
            objectName: "bannerClose"
            anchors.verticalCenter: parent.verticalCenter
            visible: banner.closable
            glyph: "close"
            text: "Close"
            onClicked: banner.closed()
        }
    }
    Rectangle {
        anchors { left: parent.left; right: parent.right; bottom: parent.bottom }
        height: Theme.borderWidth
        color: Theme.border
    }

    Accessible.role: Accessible.AlertMessage
    Accessible.name: text
}
