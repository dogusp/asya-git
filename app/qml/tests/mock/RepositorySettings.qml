import QtQuick

// Stands in for the bridge's RepositorySettings.
QtObject {
    property string folder: "/boats/longer-bow"
    property list<string> remotes: ["origin"]
    property list<string> addresses: ["https://git.example/mara/longer-bow"]
    property string remoteProblem: ""
    property bool ownIdentity: false
    property string name: "Mara Lind"
    property string email: "mara@example.org"
    property string identityProblem: ""
    property string ignoreProblem: ""
    property string account: ""
    property bool forked: true
    property bool forParent: true
    property string parentName: ""

    signal shownChanged()
    signal remoteAdded(string name)
    signal ignoredAdded(string typed)

    function setRemote(name: string, address: string, isNew: bool) { asked = [...asked, "remote " + name + " " + address + " " + isNew] }
    function removeRemote(name: string) { asked = [...asked, "remove " + name] }
    function saveIdentity(name: string, email: string) { asked = [...asked, "identity " + name + " " + email] }
    function ignore(pattern: string) { asked = [...asked, "ignore " + pattern] }
    function openIgnored() { asked = [...asked, "open"] }
    function useAccount(key: string) { account = key }
    function useFork(parent: bool) { forParent = parent }

    // Of the stand-in only.
    property var asked: []
}
