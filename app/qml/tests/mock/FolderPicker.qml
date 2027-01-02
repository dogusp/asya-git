import QtQuick

// Stands in for the bridge's FolderPicker: whoever asks gets one folder, or one program.
QtObject {
    property bool available: true
    property bool hasPrograms: true
    property bool failed: false
    property bool picking: false

    signal picked(string path)

    function pick(title: string, start: string) { picked("/boats/chosen") }
    function pickProgram(title: string, start: string) { picked("/boats/git") }
}
