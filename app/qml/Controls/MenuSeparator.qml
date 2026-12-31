import QtQuick
import QtQuick.Templates as T
import AsyaForGit

T.MenuSeparator {
    implicitWidth: Theme.space40
    implicitHeight: visible ? Theme.borderWidth + topPadding + bottomPadding : 0
    horizontalPadding: Theme.space4
    verticalPadding: Theme.space4

    contentItem: Rectangle {
        implicitHeight: Theme.borderWidth
        color: Theme.border
    }

    Accessible.role: Accessible.Separator
}
