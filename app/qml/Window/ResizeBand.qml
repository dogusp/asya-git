pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Window
import AsyaForGit

// The edges of a window without the system's frame, over everything in it: a band along each side, and along both sides at a corner.
Item {
    id: band

    Repeater {
        // The side each lies along, and for a corner the other one.
        model: [
            [Qt.TopEdge, 0], [Qt.BottomEdge, 0], [Qt.LeftEdge, 0], [Qt.RightEdge, 0],
            [Qt.TopEdge, Qt.LeftEdge], [Qt.TopEdge, Qt.RightEdge], [Qt.BottomEdge, Qt.LeftEdge], [Qt.BottomEdge, Qt.RightEdge],
            [Qt.LeftEdge, Qt.TopEdge], [Qt.RightEdge, Qt.TopEdge], [Qt.LeftEdge, Qt.BottomEdge], [Qt.RightEdge, Qt.BottomEdge]
        ]

        delegate: Item {
            id: grip

            required property var modelData
            readonly property int side: modelData[0]
            readonly property int corner: modelData[1]
            readonly property int edges: side | corner
            readonly property bool level: side === Qt.TopEdge || side === Qt.BottomEdge
            readonly property real length: corner !== 0 ? Theme.resizeCorner : (level ? band.width : band.height) - 2 * Theme.resizeCorner

            objectName: "resizeGrip"
            width: level ? length : Theme.resizeBand
            height: level ? Theme.resizeBand : length
            x: edges & Qt.RightEdge ? band.width - width : edges & Qt.LeftEdge ? 0 : Theme.resizeCorner
            y: edges & Qt.BottomEdge ? band.height - height : edges & Qt.TopEdge ? 0 : Theme.resizeCorner

            HoverHandler {
                cursorShape: grip.corner === 0 ? (grip.level ? Qt.SizeVerCursor : Qt.SizeHorCursor)
                           : grip.edges === (Qt.TopEdge | Qt.LeftEdge) || grip.edges === (Qt.BottomEdge | Qt.RightEdge) ? Qt.SizeFDiagCursor : Qt.SizeBDiagCursor
            }
            DragHandler {
                target: null
                // The system has it from the first pixel.
                dragThreshold: 0
                onActiveChanged: if (active) grip.Window.window?.startSystemResize(grip.edges)
            }
        }
    }
}
