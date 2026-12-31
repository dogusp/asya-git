import QtQuick
import AsyaForGit

// The heading of a group in a list: "Recent", "github.com".
Item {
    property alias text: words.text

    implicitWidth: Theme.fieldWidth
    implicitHeight: words.implicitHeight + Theme.space12 + Theme.space4

    Label {
        id: words

        anchors { left: parent.left; leftMargin: Theme.space14; right: parent.right; rightMargin: Theme.space14; bottom: parent.bottom; bottomMargin: Theme.space4 }
        textStyle: Label.Sm
        tone: Label.Muted
        weight: Theme.weightSemiBold
        elide: Text.ElideRight
        Accessible.role: Accessible.Heading
    }
}
