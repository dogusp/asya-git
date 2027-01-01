import QtQuick

// Stands in for the bridge's OtherEditor.
QtObject {
    property list<string> names: []
    property int usual: -1
    property bool loading: true

    signal shownChanged()

    function open(row: int) { CheckedOut.note("open " + row) }

    // Of the stand-in only.
    function find(found: list<string>, which: int) {
        names = found
        usual = which
        loading = false
        shownChanged()
    }
}
