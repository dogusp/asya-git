pragma Singleton

import QtQuick

// Stands in for the bridge's WindowFrame. It notes what it is asked in `calls`.
QtObject {
    id: frame

    property int openLeft: 0
    property int openTop: 0
    property int openWidth: 1280
    property int openHeight: 800
    property bool placed: false
    property bool opensMaximised: false
    property bool opensFullScreen: false
    property bool blends: true
    property bool roundedBySystem: false
    property list<string> buttonsLeft: []
    property list<string> buttonsRight: ["minimise", "maximise", "close"]
    property bool maximiseOver: false
    property bool maximiseDown: false
    property int macRoom: -1
    property int sidebarWidth: 280
    property int commitFilesWidth: 250
    property int repositoryWidth: 280
    property int worktreeWidth: 230
    property int branchWidth: 230
    property bool worktreesShown: true

    signal frameChanged()
    signal maximiseClicked()

    function dress() { note("dress") }
    function placeMaximiseButton(left: int, top: int, width: int, height: int) { note("place", left, top, width, height) }
    function showMenu(left: int, top: int) { note("menu", left, top) }
    function doubleClick(): string { return doubleClickDoes }
    function remember(left: int, top: int, width: int, height: int, maximised: bool, fullScreen: bool) { note("remember", width, height, maximised, fullScreen) }
    function setPane(name: string, width: int) { note("pane", name, width) }
    function reportSidebar(shown: bool) { note("sidebar", shown) }

    // Of the stand-in only.
    property var calls: []
    property string doubleClickDoes: "maximise"
    function note(...words) { calls = [...calls, words.join(" ")] }
    function reset() {
        calls = []
        doubleClickDoes = "maximise"
        buttonsLeft = []
        buttonsRight = ["minimise", "maximise", "close"]
        maximiseOver = false
        maximiseDown = false
        macRoom = -1
        worktreesShown = true
        repositoryWidth = 280
        worktreeWidth = 230
        branchWidth = 230
    }
}
