import QtQuick
import QtQuick.Templates as T
import AsyaForGit

// A part of the toolbar with two lines: "Current branch" over "main", or with `actionFirst` the action over what is known of it,
// "Push origin" over "Last fetched 4 minutes ago". `caption` is the quiet line, `value` the strong one.
T.AbstractButton {
    id: control

    property string caption
    property string value
    property string glyph
    property bool actionFirst: false
    // The picture in the accent: there is something to send or get.
    property bool strong: false
    // Has the arrow of something that opens, and whether it is open.
    property bool opens: false
    property bool open: false
    // Commits to get and to send.
    property int behind: 0
    property int ahead: 0
    // 0 to 1 while something runs, below 0 when nobody knows how far it is.
    property bool running: false
    property real progress: -1
    property string keys
    // Why it can't be pressed.
    property string reason

    readonly property string counts: [
        behind > 0 ? behind + (behind === 1 ? " commit" : " commits") + " to pull" : "",
        ahead > 0 ? ahead + (ahead === 1 ? " commit" : " commits") + " to push" : ""
    ].filter(part => part.length > 0).join(", ")

    implicitWidth: Theme.toolbarBranch
    implicitHeight: Theme.toolbarHeight
    horizontalPadding: Theme.space14
    verticalPadding: 0
    focusPolicy: Qt.StrongFocus
    // Off as well: the pointer finds out why.
    hoverEnabled: true

    contentItem: Item {
        Icon {
            id: picture

            anchors.verticalCenter: parent.verticalCenter
            size: Theme.iconToolbar
            glyph: control.glyph
            color: !control.enabled ? Theme.faint : control.strong ? Theme.accent : Theme.muted
        }
        Column {
            anchors { left: parent.left; leftMargin: picture.visible ? picture.width + Theme.space12 : 0; right: ends.left; rightMargin: ends.width > 0 ? Theme.space8 : 0; verticalCenter: parent.verticalCenter }

            Label {
                objectName: "toolbarFirst"
                width: parent.width
                textStyle: control.actionFirst ? Label.Base : Label.Sm
                tone: control.actionFirst ? Label.Normal : Label.Muted
                weight: control.actionFirst ? Theme.weightSemiBold : Theme.weightRegular
                text: control.actionFirst ? control.value : control.caption
                elide: Text.ElideRight
                Accessible.ignored: true
            }
            Label {
                objectName: "toolbarSecond"
                width: parent.width
                textStyle: control.actionFirst ? Label.Sm : Label.Base
                tone: control.actionFirst ? Label.Muted : Label.Normal
                weight: control.actionFirst ? Theme.weightRegular : Theme.weightSemiBold
                text: control.actionFirst ? control.caption : control.value
                elide: Text.ElideRight
                Accessible.ignored: true
            }
        }
        Row {
            id: ends

            anchors { right: parent.right; verticalCenter: parent.verticalCenter }
            spacing: Theme.space6

            Pill {
                objectName: "toolbarBehind"
                anchors.verticalCenter: parent.verticalCenter
                visible: control.behind > 0
                glyph: "arrow-down"
                text: control.behind
                Accessible.ignored: true
            }
            Pill {
                objectName: "toolbarAhead"
                anchors.verticalCenter: parent.verticalCenter
                visible: control.ahead > 0
                glyph: "arrow-up"
                text: control.ahead
                Accessible.ignored: true
            }
            Icon {
                objectName: "toolbarArrow"
                anchors.verticalCenter: parent.verticalCenter
                size: Theme.iconSmall
                glyph: !control.opens ? "" : control.open ? "chevron-up" : "chevron-down"
            }
        }
    }

    background: Rectangle {
        color: control.open ? Theme.pane : Theme.none

        PressFill {
            hovered: control.enabled && control.hovered && !control.open
            pressed: control.down
        }
        Rectangle {
            anchors { right: parent.right; top: parent.top; bottom: parent.bottom }
            width: Theme.borderWidth
            color: Theme.border
        }
        ProgressBar {
            objectName: "toolbarProgress"
            anchors { left: parent.left; right: parent.right; bottom: parent.bottom }
            height: Theme.toolbarProgress
            visible: control.running
            name: control.value
            value: control.progress
        }
        FocusRing {
            shown: control.visualFocus
            inside: true
        }
    }

    ToolTip {
        // The lines may be cut short.
        text: control.enabled || control.reason.length === 0 ? (control.actionFirst ? control.value : control.caption + ": " + control.value) : control.reason
        keys: control.keys
        wanted: (control.hovered || control.visualFocus) && !control.down && !control.open
    }

    Keys.onPressed: (event) => {
        const enter = event.key === Qt.Key_Return || event.key === Qt.Key_Enter
        if (!enter && !(opens && !open && event.key === Qt.Key_Down))
            return
        event.accepted = true
        if (!event.isAutoRepeat)
            click()
    }

    Accessible.role: opens ? Accessible.ButtonDropDown : Accessible.Button
    Accessible.name: actionFirst ? value : caption + ", " + value
    Accessible.description: [actionFirst ? caption : "", counts, enabled || reason === caption ? "" : reason, Theme.shownKeys(keys)].filter(part => part.length > 0).join(", ")
    Accessible.expandable: opens
    Accessible.expanded: open
    Accessible.onPressAction: control.click()
}
