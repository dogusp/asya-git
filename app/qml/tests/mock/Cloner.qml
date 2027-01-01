import QtQuick
import AsyaForGit

// Stands in for the bridge's Cloner.
QtObject {
    property string usualFolder: "/boats"
    property bool busy: false
    property bool stopping: false
    property real part: -1
    property string words: ""
    property string problem: ""
    property string addressProblem: ""
    property string folderProblem: ""
    property bool needsSignIn: false

    signal finished()

    function target(address: string, parent: string): string { return address.length > 0 ? parent + "/" + address.split("/").pop() : "" }
    function cloneIt(address: string, parent: string, account: string) {
        Repository.calls = [...Repository.calls, ["clone", address, parent, account].join(" ")]
        busy = true
        words = "Getting it, 45 %"
        part = 0.45
    }
    function cloneAgain(key: string) {
        Repository.calls = [...Repository.calls, "clone again " + key]
        busy = true
    }
    function stop() {
        Repository.calls = [...Repository.calls, "stop"]
        stopping = true
    }
    function forget() { problem = "" }
}
