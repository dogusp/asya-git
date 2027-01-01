import QtQuick

// Stands in for the bridge's ProgramChoice.
QtObject {
    id: choice

    property list<string> names: []
    property int current: -1
    property bool own: false
    property string program: ""
    property string arguments: ""
    property string problem: ""

    signal shownChanged()

    function begin(kind: string) {
        names = ["The first one found (Kate)", "Kate", "A command of your own"]
        current = 0
        shownChanged()
    }
    function choose(row: int) {
        current = row
        own = row === names.length - 1
        // Inside a function the bare name is JavaScript's own.
        choice.arguments = own ? "%TARGET_PATH%" : ""
        shownChanged()
    }
    function setOwn(program: string, args: string) { kept = [program, args] }

    // Of the stand-in only.
    property var kept: []
}
