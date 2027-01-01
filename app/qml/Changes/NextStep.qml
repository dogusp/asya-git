import QtQuick
import AsyaForGit

// A card on the page for when there is nothing to commit: what can be done, why, and its button.
Rectangle {
    id: card

    property string title
    property string text
    property string action
    property string keys
    property string reason
    property bool usable: true
    // The one that makes most sense now.
    property bool wanted: false

    signal chosen()

    implicitHeight: Math.max(words.implicitHeight, button.implicitHeight) + 2 * Theme.space14
    color: Theme.raised
    radius: Theme.radiusCard
    border.width: Theme.borderWidth
    border.color: Theme.border

    Column {
        id: words

        anchors { left: parent.left; leftMargin: Theme.space16; right: button.left; rightMargin: Theme.space16; verticalCenter: parent.verticalCenter }
        spacing: Theme.space2

        Label {
            width: parent.width
            weight: Theme.weightSemiBold
            text: card.title
            wrapMode: Text.Wrap
        }
        Label {
            width: parent.width
            visible: text.length > 0
            textStyle: Label.Md
            tone: Label.Muted
            text: card.text
            wrapMode: Text.Wrap
        }
    }
    Button {
        id: button

        objectName: "stepButton"
        anchors { right: parent.right; rightMargin: Theme.space16; verticalCenter: parent.verticalCenter }
        kind: card.wanted ? Button.Primary : Button.Ordinary
        text: card.action
        keys: card.keys
        enabled: card.usable
        reason: card.reason
        onClicked: card.chosen()
        Accessible.description: card.text
    }

    Accessible.role: Accessible.Grouping
    Accessible.name: title
}
