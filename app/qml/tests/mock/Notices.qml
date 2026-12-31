pragma Singleton

import QtQuick

// Stands in for the bridge's Notices.
QtObject {
    property int bannerKind: 0
    property string bannerText: ""
    property string bannerAction: ""
    property bool hasProblem: false
    property string problemTitle: ""
    property string problemText: ""
    property string problemDetails: ""
    property list<string> problemWays: []

    signal shownChanged()

    function actOnBanner() { calls = [...calls, "act"] }
    function closeBanner() { calls = [...calls, "close"] }
    function closeProblem(way: int) {
        calls = [...calls, "way " + way]
        const next = waiting.shift()
        fail(next)
    }

    // Of the stand-in only.
    property var calls: []
    property var waiting: []
    // `trouble` has title, text, details and ways; nothing for none.
    function fail(trouble: var) {
        hasProblem = trouble !== undefined
        problemTitle = trouble?.title ?? ""
        problemText = trouble?.text ?? ""
        problemDetails = trouble?.details ?? ""
        problemWays = trouble?.ways ?? []
        shownChanged()
    }
    function reset() {
        waiting = []
        fail(undefined)
        calls = []
        bannerKind = 0
        bannerText = ""
        bannerAction = ""
    }
}
