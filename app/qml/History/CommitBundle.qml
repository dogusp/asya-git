import QtQuick
import AsyaForGit

// Commits that are pulled out of the list, under the pointer. It belongs to the window, as it goes to the toolbar too.
Rectangle {
    id: bundle

    property int count: 1
    // One a line, for who takes them: the id, and after it the summary.
    property string ids

    // It begins: the time to set `ids`.
    signal taken()

    function follow(place: point) {
        x = place.x + Theme.space8
        y = place.y + Theme.space8
        if (Drag.active)
            return
        taken()
        Drag.start()
    }
    function end() {
        if (Drag.active)
            Drag.drop()
        ids = ""
    }
    // Nobody gets them.
    function cancel() {
        if (Drag.active)
            Drag.cancel()
        ids = ""
    }

    z: 1
    visible: Drag.active
    width: words.implicitWidth + 2 * Theme.space10
    height: words.implicitHeight + 2 * Theme.space4
    radius: Theme.radiusControl
    color: Theme.raised
    border.width: Theme.borderWidth
    border.color: Theme.borderStrong
    Drag.keys: ["commits"]
    Drag.hotSpot: Qt.point(-Theme.space8, -Theme.space8)

    Label {
        id: words

        anchors.centerIn: parent
        textStyle: Label.Md
        text: bundle.count === 1 ? "1 commit" : bundle.count + " commits"
    }
}
