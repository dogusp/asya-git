import QtQuick

// Stands in for the bridge's Identity.
QtObject {
    property string name: "Mara Lind"
    property string email: "mara@example.org"
    property bool busy: false
    property bool noGit: false
    property string problem: ""
    property string nameProblem: ""
    property string emailProblem: ""

    signal shownChanged()
    signal saved()

    function look() { looks += 1 }
    function save(name: string, email: string) {
        given = name + " " + email
        saved()
    }

    // Of the stand-in only.
    property int looks: 0
    property string given: ""
}
