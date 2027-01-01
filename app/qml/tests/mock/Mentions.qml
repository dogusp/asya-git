pragma Singleton

import QtQuick

// Stands in for the bridge's Mentions: it knows two people.
QtObject {
    property int from: -1
    property list<string> inserts: []
    property list<string> names: []
    property list<string> details: []

    signal shownChanged()

    function look(text: string, cursor: int, forCoAuthor: bool) {
        const mark = text.lastIndexOf("@", cursor - 1)
        if (mark < 0 || text.slice(mark, cursor).includes(" ")) {
            leave()
            return
        }
        from = mark
        names = ["mara", "tove"]
        details = ["Mara Lind", "<b>Tove</b>"]
        inserts = forCoAuthor ? ["Mara Lind <mara@example.org>", "Tove <tove@example.org>"] : ["@mara", "@tove"]
        shownChanged()
    }
    function leave() {
        from = -1
        names = []
        details = []
        inserts = []
        shownChanged()
    }
}
