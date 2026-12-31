import QtQuick
import QtQuick.Effects
import AsyaForGit

// The ground of what floats: menus and tooltips are `raised` with a small shadow, dialogs stand on `window` with a large one.
Item {
    id: surface

    property bool large: false
    property real radius: large ? Theme.radiusLarge : Theme.radiusFloating
    // Square where it hangs from something.
    property real topRadius: radius
    property color color: large ? Theme.window : Theme.raised

    RectangularShadow {
        objectName: "shadow"
        anchors.fill: parent
        offset: Qt.vector2d(0, surface.large ? Theme.shadowDialogOffset : Theme.shadowPopupOffset)
        blur: surface.large ? Theme.shadowDialogBlur : Theme.shadowPopupBlur
        radius: surface.radius
        topLeftRadius: surface.topRadius
        topRightRadius: surface.topRadius
        color: surface.large ? Theme.shadowDialogColor : Theme.shadowPopupColor
    }
    Rectangle {
        objectName: "surface"
        anchors.fill: parent
        radius: surface.radius
        topLeftRadius: surface.topRadius
        topRightRadius: surface.topRadius
        color: surface.color
        border.width: Theme.floatingFrame
        border.color: Theme.borderStrong
    }
}
