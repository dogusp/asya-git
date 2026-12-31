import QtQuick
import AsyaForGit

// What became of a file: a square with a sign, so that the colour is never alone. `change` is the core's word for it; one that is
// not known shows and says nothing.
Icon {
    property string change
    // On a chosen row.
    property bool onAccent: false

    readonly property var meanings: ({
        "modified": ["Modified", Theme.warning],
        "added": ["Added", Theme.positive],
        "deleted": ["Deleted", Theme.negative],
        "renamed": ["Renamed", Theme.accent],
        "conflicted": ["Conflicted", Theme.warning]
    })
    readonly property var meaning: meanings.hasOwnProperty(change) ? meanings[change] : null
    readonly property string spoken: meaning?.[0] ?? ""

    glyph: meaning ? "state-" + change : ""
    color: !enabled ? Theme.faint : onAccent ? Theme.accentOn : meaning?.[1] ?? Theme.muted

    Accessible.ignored: spoken.length === 0
    Accessible.role: Accessible.Graphic
    Accessible.name: spoken
}
