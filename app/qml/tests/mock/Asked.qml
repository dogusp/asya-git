pragma Singleton

import QtQuick

// Stands in for the bridge's Asked.
QtObject {
    property string number: ""
    property string title: ""
    property string text: ""
    property string elsewhere: ""
    property string subject: ""
    property string user: ""
    property string quote: ""
    property string keyKind: ""
    property string fingerprint: ""
    property string warning: ""
    property string hint: ""
    property string details: ""
    property string field: ""
    property string problem: ""
    property bool canRemember: false
    property bool needsText: false
    property bool startsInField: false
    property string yes: ""
    property string leave: ""

    signal shownChanged()

    function accept(number: string) { over(number, "accept " + number) }
    function giveText(number: string, text: string, remember: bool): bool {
        if (text.length > longest)
            return false
        over(number, "text " + number + " " + text + " " + remember)
        return true
    }
    function decline(number: string) { over(number, "decline " + number) }

    // Of the stand-in only.
    property var calls: []
    property int longest: 1023
    // `question` has what differs from nothing; nothing for none.
    function ask(question: var) {
        number = question?.number ?? ""
        title = question?.title ?? ""
        text = question?.text ?? ""
        elsewhere = question?.elsewhere ?? ""
        subject = question?.subject ?? ""
        user = question?.user ?? ""
        quote = question?.quote ?? ""
        keyKind = question?.keyKind ?? ""
        fingerprint = question?.fingerprint ?? ""
        warning = question?.warning ?? ""
        hint = question?.hint ?? ""
        details = question?.details ?? ""
        field = question?.field ?? ""
        problem = question?.problem ?? ""
        canRemember = question?.canRemember ?? false
        needsText = question?.needsText ?? true
        startsInField = question?.startsInField ?? true
        yes = question?.yes ?? ""
        leave = question?.leave ?? "Cancel"
        shownChanged()
    }
    // As the real one, it passes over what is not asked any more.
    function over(asked: string, call: string) {
        if (asked !== number)
            return
        calls = [...calls, call]
        ask(undefined)
    }
    function reset() {
        ask(undefined)
        calls = []
        longest = 1023
    }
}
