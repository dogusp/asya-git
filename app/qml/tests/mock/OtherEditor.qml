import QtQuick

// Stands in for the bridge's OtherEditor.
QtObject {
    property list<string> names: []
    property int usual: -1
    property bool loading: true

    signal shownChanged()

    function open(row: int) { CheckedOut.note("open " + row) }

    // Of the stand-in only. Not a list<string>: an empty one that goes through a function comes out with one empty text in it.
    function find(found: var, which: int) {
        names = found
        usual = which
        loading = false
        shownChanged()
    }
}
