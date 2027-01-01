import QtQuick

// Stands in for the bridge's GitChoice: only /boats/git is one.
QtObject {
    property string program: "/usr/bin/git"
    property string version: "2.52.0"
    property bool chosen: false
    property bool busy: false
    property string problem: ""
    property string branch: "main"
    property string branchProblem: ""

    signal shownChanged()
    signal taken()

    function look() { shownChanged() }
    function choose(path: string) {
        problem = path.length > 0 && path !== "/boats/git" ? "This one is not used." : ""
        if (problem.length > 0)
            return
        chosen = path.length > 0
        taken()
    }
    function setBranch(name: string) { branch = name }
}
