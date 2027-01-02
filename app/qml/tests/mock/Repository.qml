pragma Singleton

import QtQuick

// Stands in for the bridge's Repository.
QtObject {
    property string page: "repository"
    property bool shown: false
    property string key: ""
    property string name: ""
    property string folder: ""
    property string coming: ""
    property int question: 0
    property string questionFolder: ""
    property bool questionOfOwner: false
    property list<string> questionPrograms: []

    // `shownChanged`, which tells of all of it, comes with `shown`.
    signal wanted(string dialog, string text)

    function answer(number: int, agrees: bool) { calls = [...calls, "answer " + number + " " + agrees] }
    function open(key: string) { calls = [...calls, "open " + key] }
    function nameOf(key: string): string { return names[key] ?? "" }
    function folderOf(key: string): string { return names[key] ? "/boats/" + names[key] : "" }
    function addressOf(key: string): string { return key === "1" ? "https://git.example/harbour/lamp" : "" }
    function removeAsking(key: string) { calls = [...calls, "remove asking " + key] }
    function remove(key: string, trash: bool) { calls = [...calls, "remove " + key + " " + trash] }
    function rename(key: string, name: string) { calls = [...calls, "rename " + key + " " + name] }
    function showOutside(key: string, program: string) { calls = [...calls, "show " + key + " " + program] }
    function whyNoPage(key: string): string { return addressOf(key).length > 0 ? "" : "This repository is at no service" }
    function showPage(key: string) { calls = [...calls, "page " + key] }
    function want(dialog: string, text: string) { wanted(dialog, text) }
    function endWelcome() { calls = [...calls, "end welcome"] }
    function setSeen(isSeen: bool) { calls = [...calls, "seen " + isSeen] }
    function setActive(isActive: bool) { active = isActive }

    // Of the stand-in only.
    property var calls: []
    property bool active: false
    property var names: ({ "1": "lamp", "2": "bow" })
    function reset() {
        page = "repository"
        shown = false
        key = ""
        name = ""
        folder = ""
        coming = ""
        question = 0
        questionFolder = ""
        questionOfOwner = false
        questionPrograms = []
        calls = []
    }
}
