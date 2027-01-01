import QtQuick
import AsyaForGit

// Stands in for the bridge's RepositoryMaker: the name "lamp" is taken.
QtObject {
    property string startName: ""
    property string startFolder: "/boats"
    property list<string> ignores: ["None", "Rust"]
    property list<string> licences: ["None", "MIT"]
    property bool busy: false
    property string problem: ""
    property string nameProblem: ""
    property string folderProblem: ""
    property string existing: ""

    signal finished()

    function begin(folder: string) {
        const cut = folder.lastIndexOf("/")
        startName = folder.slice(cut + 1)
        startFolder = folder.slice(0, cut)
    }
    function target(name: string, parent: string): string { return name.length > 0 ? parent + "/" + name : "" }
    function create(name: string, description: string, parent: string, readme: bool, ignore: int, licence: int) {
        Repository.calls = [...Repository.calls, ["create", name, description, parent, readme, ignore, licence].join(" ")]
        if (name === "lamp") {
            problem = "There is a repository in this folder already."
            existing = parent + "/" + name
        } else {
            finished()
        }
    }
    function forget() {
        problem = ""
        existing = ""
    }
}
