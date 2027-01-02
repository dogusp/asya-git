import QtQuick
import AsyaForGit

// What all questions of SSH and Git have in common (`app/src/asked.rs`): the question as it was when the dialog opened, what it is about, and its end.
// Closing it says no. It goes by itself when nobody waits for the answer any more.
//
// It can open under the hands of somebody who types or clicks elsewhere, or in the place of another question. So it answers nothing and can't be left
// until no key and no click came for a moment: what comes before that was meant for something else. Then the keyboard goes to `starts`.
Dialog {
    id: dialog

    // Where the keyboard starts.
    property Item starts: null
    // So long it has to be quiet, in milliseconds.
    property int quietTime: 500
    property bool settled: false

    // The number of the question. Another one can come while this is read, so it keeps what it shows, and the answer names the number.
    property string start
    property bool answered: false
    property string text
    property string elsewhere
    property string subject
    property string user
    property string quote
    property string warning
    property string hint
    property string yesWords
    property string leaveWords: "Cancel"

    // All of it that is no field, for a screen reader. What is typed is never in it.
    readonly property string spoken: [elsewhere, text, subject, user.length > 0 ? "Your user there: " + user : "", warning, hint].filter(part => part.length > 0).join("\n")

    locked: !settled
    initialFocusItem: shield

    // A key that is held down goes on coming, and it waits for its end too.
    function wait() {
        quiet.restart()
    }
    function settle() {
        settled = true
        if (!visible || !starts)
            return
        // What has opened above meanwhile keeps the keyboard. This gets it when that closes.
        const above = keeper.popupOf(starts.Window.window?.activeFocusItem ?? null)
        if (above && above !== keeper.item)
            starts.focus = true
        else
            keeper.give(starts, keeper.reason)
    }
    function leave() {
        if (settled)
            close()
    }
    function describe() {
        if (keeper?.item)
            keeper.item.Accessible.description = spoken
    }
    onSpokenChanged: describe()

    // Runs `say`, which gives the answer and tells whether it was taken, and closes.
    function answer(say: var) {
        if (answered || !settled)
            return
        // Before it is given: the next question comes at once.
        answered = true
        answered = say()
        if (answered)
            close()
    }
    function look() {
        if (Asked.number === start)
            elsewhere = Asked.elsewhere
        else if (visible)
            close()
    }

    onClosed: if (!answered) Asked.decline(start)
    onOpened: {
        if (!settled)
            wait()
        look()
    }
    Component.onCompleted: {
        describe()
        if (Asked.number !== start)
            return
        title = Asked.title
        text = Asked.text
        elsewhere = Asked.elsewhere
        subject = Asked.subject
        user = Asked.user
        quote = Asked.quote
        warning = Asked.warning
        hint = Asked.hint
        yesWords = Asked.yes
        leaveWords = Asked.leave
    }

    readonly property Timer quiet: Timer {
        interval: dialog.quietTime
        onTriggered: dialog.settle()
    }

    // Lies over all of the dialog and takes its keys and clicks. The wheel still scrolls.
    readonly property MouseArea shield: MouseArea {
        objectName: "askedShield"
        parent: dialog.keeper.item
        anchors.fill: parent
        z: 10
        visible: !dialog.settled
        acceptedButtons: Qt.AllButtons
        hoverEnabled: true
        onPressed: dialog.wait()
        onDoubleClicked: dialog.wait()
        // No shortcut of the window either.
        Keys.onShortcutOverride: (event) => event.accepted = true
        Keys.onPressed: (event) => {
            event.accepted = true
            dialog.wait()
        }
        Keys.onReleased: (event) => event.accepted = true
        Accessible.ignored: true
    }

    readonly property Connections news: Connections {
        target: Asked

        function onShownChanged() {
            dialog.look()
        }
    }

    Label {
        objectName: "askedElsewhere"
        width: parent.width
        visible: text.length > 0
        weight: Theme.weightSemiBold
        text: dialog.elsewhere
        wrapMode: Text.WrapAtWordBoundaryOrAnywhere
    }
    Label {
        objectName: "askedText"
        width: parent.width
        text: dialog.text
        wrapMode: Text.Wrap
    }
    Label {
        objectName: "askedSubject"
        width: parent.width
        visible: text.length > 0
        textStyle: Label.Mono
        text: dialog.subject
        wrapMode: Text.WrapAnywhere
    }
    // Apart from the server: the name comes from the address of a remote, and can be made to look like one.
    Column {
        width: parent.width
        visible: dialog.user.length > 0

        Label {
            width: parent.width
            textStyle: Label.Md
            tone: Label.Muted
            text: "Your user there"
            wrapMode: Text.Wrap
        }
        Label {
            objectName: "askedUser"
            width: parent.width
            textStyle: Label.Mono
            text: dialog.user
            wrapMode: Text.WrapAnywhere
        }
    }
    // In a frame of its own, so that a stranger's words are never taken for ours.
    TextArea {
        objectName: "askedQuote"
        width: parent.width
        visible: text.length > 0
        name: "The question"
        mono: true
        readOnly: true
        text: dialog.quote
    }
    Note {
        objectName: "askedWarning"
        width: parent.width
        visible: text.length > 0
        kind: Note.Warning
        text: dialog.warning
    }
    Note {
        objectName: "askedHint"
        width: parent.width
        visible: text.length > 0
        kind: Note.Info
        text: dialog.hint
    }
}
