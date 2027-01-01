import QtQuick
import AsyaForGit

// Stands in for the bridge's RepositoryFinder: there is a repository where the path ends with "lamp".
QtObject {
    property bool busy: false
    property string problem: ""
    property bool nothingThere: false

    signal finished()

    function add(folder: string) { look("add " + folder, folder) }
    function locate(key: string, folder: string) { look("locate " + key + " " + folder, folder) }
    function forget() {
        problem = ""
        nothingThere = false
    }

    // Of the stand-in only.
    function look(call: string, folder: string) {
        Repository.calls = [...Repository.calls, call]
        nothingThere = !folder.endsWith("lamp")
        problem = nothingThere ? "There is no repository in this folder." : ""
        if (!nothingThere)
            finished()
    }
}
