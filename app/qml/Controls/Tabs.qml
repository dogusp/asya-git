pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Templates as T
import AsyaForGit

// Tabs over a pane, sharing its width. `tabs` is a list of { text, count }; a count of 0 or none shows no pill. One Tab stop, the
// arrows change the tab. It asks with `asked(index)`; who keeps the choice sets `currentIndex`.
FocusScope {
    id: bar

    required property string name
    required property var tabs
    property int currentIndex: 0

    signal asked(int index)

    function goTo(index: int) {
        const count = buttons.count
        if (count === 0)
            return
        const next = (index + count) % count
        buttons.itemAt(next).forceActiveFocus(Qt.TabFocusReason)
        if (next !== currentIndex)
            asked(next)
    }

    implicitWidth: Theme.sidebarWidth
    implicitHeight: Theme.tabHeight + Theme.borderWidth

    Row {
        anchors { left: parent.left; right: parent.right; top: parent.top }

        Repeater {
            id: buttons

            model: bar.tabs

            T.AbstractButton {
                id: tab

                required property int index
                required property var modelData
                readonly property bool current: index === bar.currentIndex
                readonly property int number: modelData.count ?? 0

                objectName: "tab" + index
                width: bar.width / Math.max(1, buttons.count)
                height: Theme.tabHeight
                text: modelData.text
                focus: current
                focusPolicy: Qt.StrongFocus
                activeFocusOnTab: current
                hoverEnabled: enabled
                onClicked: if (!current) bar.asked(index)

                contentItem: Item {
                    Row {
                        anchors.centerIn: parent
                        spacing: Theme.space8

                        Label {
                            width: Math.min(Math.ceil(implicitWidth), tab.width - 2 * Theme.space8 - (pill.visible ? pill.width + parent.spacing : 0))
                            text: tab.text
                            tone: tab.current ? Label.Normal : Label.Muted
                            weight: tab.current ? Theme.weightSemiBold : Theme.weightRegular
                            elide: Text.ElideRight
                            Accessible.ignored: true
                        }
                        Pill {
                            id: pill

                            anchors.verticalCenter: parent.verticalCenter
                            visible: tab.number > 0
                            text: tab.number
                            Accessible.ignored: true
                        }
                    }
                }
                background: Item {
                    PressFill {
                        hovered: tab.enabled && tab.hovered
                        pressed: tab.down
                    }
                    Rectangle {
                        objectName: "tabLine"
                        anchors { left: parent.left; right: parent.right; bottom: parent.bottom }
                        height: Theme.tabUnderline
                        visible: tab.current
                        color: tab.enabled ? Theme.accent : Theme.faint
                    }
                    FocusRing {
                        shown: tab.visualFocus
                        inside: true
                    }
                }

                Accessible.role: Accessible.PageTab
                Accessible.name: number > 0 ? text + ", " + number : text
                Accessible.selectable: true
                Accessible.selected: current
                Accessible.onPressAction: tab.click()
            }
        }
    }
    Rectangle {
        anchors { left: parent.left; right: parent.right; bottom: parent.bottom }
        height: Theme.borderWidth
        color: Theme.border
    }

    Keys.onPressed: (event) => {
        if (event.modifiers & ~Qt.KeypadModifier)
            return
        if (event.key === Qt.Key_Left)
            goTo(currentIndex - 1)
        else if (event.key === Qt.Key_Right)
            goTo(currentIndex + 1)
        else if (event.key === Qt.Key_Home)
            goTo(0)
        else if (event.key === Qt.Key_End)
            goTo(buttons.count - 1)
        else
            return
        event.accepted = true
    }

    Accessible.role: Accessible.PageTabList
    Accessible.name: name
}
