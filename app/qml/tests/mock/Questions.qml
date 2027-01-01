pragma Singleton

import QtQuick

// Stands in for the bridge's Questions.
QtObject {
    property int number: 0
    property string title: ""
    property string text: ""
    property list<string> lines: []
    property list<string> ways: []
    property bool deletes: false
    property int deleting: 0
    property string leave: ""
    property bool canStopAsking: false

    signal shownChanged()

    function answer(number: int, way: int, neverAgain: bool) {
        calls = [...calls, "answer " + number + " " + way + " " + neverAgain]
        if (number === this.number)
            ask(waiting.shift())
    }

    // Of the stand-in only.
    property var calls: []
    property var waiting: []
    property int last: 0
    // `question` has title, text, lines, ways, deletes, leave and canStopAsking; nothing for none.
    function ask(question: var) {
        number = question ? ++last : 0
        title = question?.title ?? ""
        text = question?.text ?? ""
        lines = question?.lines ?? []
        ways = question?.ways ?? []
        deletes = question?.deletes ?? false
        deleting = question?.deleting ?? (deletes ? 1 : 0)
        leave = question?.leave ?? "Cancel"
        canStopAsking = question?.canStopAsking ?? false
        shownChanged()
    }
    function reset() {
        waiting = []
        last = 0
        ask(undefined)
        calls = []
    }
}
