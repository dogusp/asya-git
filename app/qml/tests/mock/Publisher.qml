import QtQuick
import AsyaForGit

// Stands in for the bridge's Publisher: under the second owner everybody sees everything.
QtObject {
    property string usualName: "lamp"
    property list<string> owners: []
    property bool hasInternal: false
    property bool loading: false
    property bool busy: false
    property bool stopping: false
    property string problem: ""
    property string nameProblem: ""
    property bool needsSignIn: false

    signal finished()

    function load(account: string) {
        Repository.calls = [...Repository.calls, "owners " + account]
        owners = account.length > 0 ? ["mara", "harbour"] : []
    }
    function alwaysPublic(owner: int): bool { return owner === 1 }
    function publish(owner: int, name: string, description: string, seenBy: string, ssh: bool) {
        Repository.calls = [...Repository.calls, ["publish", owner, name, description, seenBy, ssh].join(" ")]
        busy = true
    }
    function stop() {
        Repository.calls = [...Repository.calls, "stop"]
        stopping = true
    }
    function forget() {
        problem = ""
        nameProblem = ""
        needsSignIn = false
    }
}
