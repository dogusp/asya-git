import QtQuick
import QtQuick.Controls.impl as Impl
import AsyaForGit

// One of our icons (app/resources/icons), drawn in `color`. The files are black on a grid of 16 px; the tint is applied when the
// picture is loaded, not per frame.
Impl.IconImage {
    id: icon

    // The file's name without its ending. Any name that is not in `shipped` draws nothing and is never made into a path.
    property string glyph
    property int size: Theme.icon
    readonly property bool known: shipped.includes(glyph)
    readonly property list<string> shipped: [
        "add-person",
        "appearance",
        "arrow-down",
        "arrow-up",
        "bell",
        "branch",
        "check",
        "chevron-down",
        "chevron-right",
        "chevron-up",
        "close",
        "code",
        "folder",
        "help",
        "info",
        "lock",
        "minus",
        "more",
        "options",
        "person",
        "plus",
        "pull-request",
        "repository",
        "search",
        "spinner",
        "stash",
        "state-added",
        "state-conflicted",
        "state-deleted",
        "state-modified",
        "state-renamed",
        "sync",
        "warning",
        "web",
        "window-maximize",
        "window-restore"
    ]

    source: known ? Qt.resolvedUrl("../../resources/icons/" + glyph + ".svg") : ""
    sourceSize: Qt.size(size, size)
    width: size
    height: size
    color: enabled ? Theme.muted : Theme.faint
    fillMode: Image.PreserveAspectFit
    // IconImage keeps its last picture when the source is emptied.
    visible: known

    Accessible.ignored: true
}
