import QtQuick
import QtQuick.Templates as T
import AsyaForGit

// The word of one menu in the MenuBar. The letter after "&" opens it with Alt, and is underlined while the keyboard is in the bar.
T.MenuBarItem {
    id: control

    readonly property int mark: text.indexOf("&")
    readonly property string words: text.replace("&", "")
    readonly property bool showsLetter: (menuBar as MenuBar)?.showsLetters ?? false
    property bool byPointer: false

    implicitWidth: implicitContentWidth + leftPadding + rightPadding
    implicitHeight: Theme.controlSm
    horizontalPadding: Theme.space10
    verticalPadding: 0
    hoverEnabled: enabled
    font.family: Theme.fontFamily
    font.pixelSize: Theme.textBase

    onPressed: byPointer = true
    // The bar opens the menu after this handler. Opened by a key, its first entry has the keyboard.
    onTriggered: {
        if (!byPointer)
            Qt.callLater(control.enterMenu)
        byPointer = false
        const bar = menuBar as MenuBar
        if (bar)
            bar.altDown = false
    }
    function enterMenu() {
        if (menu?.visible)
            (menu as Menu)?.goTo(-1, 1)
    }

    Connections {
        target: control.menu as Menu

        function onActed() {
            (control.menuBar as MenuBar)?.leave()
        }
    }

    contentItem: Text {
        text: control.words
        textFormat: Text.PlainText
        font: control.font
        color: !control.enabled ? Theme.faint : control.highlighted ? Theme.text : Theme.textSoft
        verticalAlignment: Text.AlignVCenter

        TextMetrics {
            id: before

            font: control.font
            text: control.words.slice(0, Math.max(0, control.mark))
        }
        TextMetrics {
            id: letter

            font: control.font
            text: control.words.charAt(control.mark)
        }
        Rectangle {
            objectName: "letterLine"
            visible: control.showsLetter && control.mark >= 0
            x: before.advanceWidth
            y: parent.baselineOffset + Theme.space2
            width: letter.advanceWidth
            height: Theme.borderWidth
            color: parent.color
        }
    }

    background: Rectangle {
        radius: Theme.radiusControl
        color: control.highlighted && !Theme.contrast ? Theme.selectionInactive : Theme.none

        PressFill {
            hovered: control.enabled && (control.hovered || control.highlighted)
            radius: parent.radius
        }
        FocusRing { shown: control.visualFocus }
    }

    Accessible.role: Accessible.MenuItem
    Accessible.name: words
    Accessible.expandable: true
    Accessible.expanded: menu?.visible ?? false
    Accessible.onPressAction: control.click()
}
