import QtQuick
import AsyaForGit

// Stands in for the bridge's RemoteList.
ListModel {
    property bool loading: false
    property string problem: ""
    property bool needsSignIn: false
    property string found: ""
    property int leftOut: 0

    function load(account: string) { Repository.calls = [...Repository.calls, "load " + account] }
    function filter(text: string) { found = text }

    ListElement { owner: "harbour"; name: "lamp"; about: "Light"; address: "https://git.example/harbour/lamp"; hidden: true; fork: false; archived: false; spoken: "lamp, private, Light" }
    ListElement { owner: "mara"; name: "oar"; about: ""; address: "https://git.example/mara/oar"; hidden: false; fork: true; archived: true; spoken: "oar, a fork, archived" }
}
