import QtQuick
import QtQuick.Templates as T
import AsyaForGit

// Commits that are pulled out of the list, under the pointer. It belongs to the window, as it goes to the toolbar too.
Rectangle {
    id: bundle

    property int count: 1
    // One a line, for who takes them: the id, and after it the summary.
    property string ids

    // Somebody pulls them.
    property bool held: false

    // It begins: the time to set `ids`.
    signal taken()
    // It is over, whoever got them.
    signal ended()

    function follow(place: point) {
        x = place.x + Theme.space8
        y = place.y + Theme.space8
        if (held)
            return
        held = true
        taken()
        Drag.start()
    }
    // What takes them may close a list, and that would cancel them: both do nothing a second time.
    function end() {
        if (!held)
            return
        held = false
        Drag.drop()
        ids = ""
        ended()
    }
    // Nobody gets them.
    function cancel() {
        if (!held)
            return
        held = false
        Drag.cancel()
        ids = ""
        ended()
    }
    // The list they come from went in the middle of it, as with the repository.
    Component.onDestruction: cancel()

    // Over the list of branches as well.
    z: (T.Overlay.overlay?.z ?? 0) + 1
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
