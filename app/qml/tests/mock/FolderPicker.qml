import QtQuick

// Stands in for the bridge's FolderPicker: whoever asks gets one folder.
QtObject {
    property bool available: true
    property bool failed: false
    property bool picking: false

    signal picked(string folder)

    function pick(title: string, start: string) { picked("/boats/chosen") }
}
