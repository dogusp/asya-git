import QtQuick
import QtTest
import AsyaForGit

// What SSH and Git ask while they run: an unknown server, a passphrase and the like, and what has only to be read.
TestCase {
    id: testCase

    name: "Asked"
    width: 1000
    height: 760
    visible: true
    when: windowShown

    readonly property string fingerprint: "SHA256:+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU"
    readonly property var host: ({ number: "4", title: "Connect to this server?", text: "Compare it.", subject: "git.example (192.0.2.1)", keyKind: "ED25519",
                                   fingerprint: fingerprint, details: "No other names.", yes: "Connect" })
    readonly property var passphrase: ({ number: "5", title: "Unlock your SSH key", text: "SSH needs it:", subject: "/home/mara/.ssh/<b>id</b>",
                                         field: "Passphrase", canRemember: true, yes: "Unlock" })
    readonly property var password: ({ number: "3", title: "Send your password to this server?", text: "This server asks:", subject: "evil.example",
                                       user: "mara@github.com", warning: "Do not type a token.", field: "Password", startsInField: false, yes: "Send" })
    readonly property var touch: ({ number: "6", title: "Touch your security key", text: "SSH waits for it.", subject: "ED25519-SK " + fingerprint, leave: "Close" })

    function init() {
        mouseMove(testCase, width - 1, height - 1)
    }
    function cleanup() {
        Asked.reset()
        Shell.reset()
        Commands.reset()
        WindowFrame.reset()
        Repository.reset()
    }

    Component { id: hostMaker; AskedHostDialog {} }
    Component { id: secretMaker; AskedSecretDialog {} }
    Component { id: textMaker; AskedTextDialog {} }
    Component { id: mainMaker; Main {} }
    Component { id: aboveMaker; Dialog { title: "Above"; TextField { objectName: "aboveField"; name: "Above"; width: parent.width } } }

    // As it is once nobody types any more.
    function open(maker, question) {
        const made = openEarly(maker, question, 20)
        tryVerify(() => made.settled)
        return made
    }
    // As it is at first. `quiet` is how long nothing may come.
    function openEarly(maker, question, quiet) {
        Asked.ask(question)
        const made = createTemporaryObject(maker, testCase, { start: question.number, quietTime: quiet })
        verify(made)
        made.show(true)
        tryVerify(() => made.opened)
        return made
    }
    function part(popup, name) {
        const found = findChild(popup.contentItem, name) ?? findChild(popup.footer, name)
        verify(found, name)
        return found
    }
    function typeIn(letters) {
        for (const letter of letters)
            keyClick(letter)
    }

    // --- While somebody still types or clicks ---

    readonly property int never: 600000

    function test_what_was_meant_for_something_else_answers_nothing_data() {
        return [{ tag: "host", maker: hostMaker, question: host, starts: "askedLeave" }, { tag: "passphrase", maker: secretMaker, question: passphrase, starts: "askedField" },
                { tag: "password", maker: secretMaker, question: password, starts: "askedLeave" }, { tag: "text", maker: textMaker, question: touch, starts: "askedLeave" }]
    }
    function test_what_was_meant_for_something_else_answers_nothing(data) {
        const dialog = openEarly(data.maker, data.question, never)
        typeIn("oak")
        for (const key of [Qt.Key_Return, Qt.Key_Return, Qt.Key_Enter, Qt.Key_Space, Qt.Key_Escape, Qt.Key_Tab, Qt.Key_Return])
            keyClick(key)
        const leave = part(dialog, "askedLeave")
        const yes = part(dialog, "askedYes")
        verify(!leave.enabled && !yes.enabled)
        for (const button of [leave, yes]) {
            if (button.visible)
                mouseDoubleClickSequence(button)
        }
        mouseClick(findChild(dialog.header, "dialogClose"))
        // A screen reader presses without a mouse.
        leave.click()
        yes.click()
        compare([dialog.visible, dialog.settled, Asked.calls.length], [true, false, 0])
        if (data.maker === secretMaker)
            compare(part(dialog, "askedField").text, "")
        // Nobody is locked out: it only has to be quiet.
        dialog.quietTime = 20
        tryVerify(() => dialog.settled)
        const first = part(dialog, data.starts)
        verify((first.input ?? first).activeFocus)
        verify(leave.enabled && dialog.visible)
        keyClick(Qt.Key_Escape)
        tryVerify(() => !dialog.visible)
        compare(Asked.calls, ["decline " + data.question.number])
    }
    function test_every_key_starts_the_quiet_again() {
        const dialog = openEarly(textMaker, touch, 2000)
        wait(1200)
        keyClick("a")
        wait(1200)
        verify(!dialog.settled, "the key came in between")
        mouseClick(part(dialog, "askedText"))
        wait(1200)
        verify(!dialog.settled, "a click too")
        tryVerify(() => dialog.settled)
    }
    function test_what_opened_above_keeps_the_keyboard() {
        const dialog = openEarly(secretMaker, passphrase, 600)
        const above = createTemporaryObject(aboveMaker, testCase)
        above.show(true)
        tryVerify(() => above.opened)
        const field = findChild(above.contentItem, "aboveField")
        field.input.forceActiveFocus()
        tryVerify(() => dialog.settled)
        typeIn("oak")
        compare([field.text, part(dialog, "askedField").text], ["oak", ""])
        above.close()
        tryVerify(() => part(dialog, "askedField").input.activeFocus)
    }
    function test_what_is_typed_for_one_question_never_reaches_the_next() {
        const first = open(secretMaker, passphrase)
        typeIn("oa")
        // Nobody waits for it any more, and a server asks in its place.
        const second = openEarly(secretMaker, password, never)
        tryVerify(() => !first.visible)
        typeIn("k")
        keyClick(Qt.Key_Return)
        compare([part(first, "askedField").text, part(second, "askedField").text], ["", ""])
        compare([second.visible, Asked.calls.length], [true, 0])
        second.quietTime = 20
        tryVerify(() => second.settled)
        typeIn("k")
        compare(part(second, "askedField").text, "", "the keyboard is on Cancel")
    }

    // --- A server that is not known ---

    function test_an_unknown_server_is_shown_with_its_fingerprint() {
        const dialog = open(hostMaker, host)
        compare([dialog.title, part(dialog, "askedText").text, part(dialog, "askedSubject").text], [host.title, host.text, host.subject])
        const shown = part(dialog, "askedFingerprint")
        compare([shown.text, shown.label, shown.readOnly], [fingerprint, "Fingerprint of its ED25519 key", true])
        verify(!part(dialog, "askedWarning").visible && !part(dialog, "askedHint").visible && !part(dialog, "askedQuote").visible)
        part(dialog, "askedCopy").click()
        compare(Shell.copied, fingerprint)
        verify(!part(dialog, "askedDetails").visible)
        part(dialog, "askedMore").click()
        verify(part(dialog, "askedDetails").visible)
        compare(part(dialog, "askedDetails").text, host.details)
        compare(Asked.calls, [], "looking is no answer")
    }
    function test_enter_and_escape_do_not_connect_data() {
        return [{ tag: "Enter", key: Qt.Key_Return }, { tag: "Escape", key: Qt.Key_Escape }]
    }
    function test_enter_and_escape_do_not_connect(data) {
        const dialog = open(hostMaker, host)
        verify(part(dialog, "askedLeave").activeFocus, "the keyboard starts on Cancel")
        keyClick(data.key)
        tryVerify(() => !dialog.visible)
        compare(Asked.calls, ["decline 4"])
    }
    function test_only_its_own_button_connects() {
        const dialog = open(hostMaker, host)
        keyClick(Qt.Key_Tab, Qt.ShiftModifier)
        verify(part(dialog, "askedYes").activeFocus)
        keyClick(Qt.Key_Return)
        tryVerify(() => !dialog.visible)
        compare(Asked.calls, ["accept 4"], "closing afterwards says nothing more")
    }
    function test_what_speaks_for_care_is_seen() {
        const dialog = open(hostMaker, Object.assign({}, host, { warning: "Another kind is known.", hint: "No remote names it." }))
        compare([part(dialog, "askedWarning").text, part(dialog, "askedHint").text], ["Another kind is known.", "No remote names it."])
        verify(part(dialog, "askedWarning").visible && part(dialog, "askedHint").visible)
    }

    // --- Something to type ---

    function test_a_passphrase_is_typed_hidden_and_sent_by_enter() {
        const dialog = open(secretMaker, passphrase)
        const field = part(dialog, "askedField")
        verify(field.input.activeFocus)
        compare([field.label, field.input.echoMode, field.input.Accessible.description], ["Passphrase", TextInput.Password, "Passphrase"])
        verify(field.input.Accessible.passwordEdit)
        verify(!part(dialog, "askedYes").enabled)
        keyClick(Qt.Key_Return)
        compare([dialog.visible, Asked.calls.length], [true, 0], "nothing was typed yet")
        typeIn("oak")
        verify(field.input.displayText !== "oak")
        keyClick(Qt.Key_Return)
        tryVerify(() => !dialog.visible)
        compare(Asked.calls, ["text 5 oak false"])
        compare(field.text, "", "it is kept nowhere")
    }
    function test_it_is_remembered_only_if_wanted() {
        const dialog = open(secretMaker, passphrase)
        typeIn("oak")
        keyClick(Qt.Key_Tab)
        const box = part(dialog, "askedRemember")
        verify(box.visible && box.activeFocus)
        compare([box.Accessible.name, box.checkState], ["Remember it", CheckBox.Off])
        keyClick(Qt.Key_Space)
        compare(box.checkState, CheckBox.On)
        part(dialog, "askedYes").click()
        compare(Asked.calls, ["text 5 oak true"])
    }
    function test_what_can_not_be_remembered_has_no_box() {
        const dialog = open(secretMaker, Object.assign({}, passphrase, { canRemember: false }))
        verify(!part(dialog, "askedRemember").visible)
    }
    function test_closing_gives_nothing() {
        const dialog = open(secretMaker, passphrase)
        typeIn("oak")
        keyClick(Qt.Key_Escape)
        tryVerify(() => !dialog.visible)
        compare(Asked.calls, ["decline 5"])
        compare(part(dialog, "askedField").text, "")
    }
    function test_a_wrong_one_is_said_until_something_is_typed() {
        const dialog = open(secretMaker, Object.assign({}, passphrase, { problem: "That was not the passphrase of this key." }))
        const field = part(dialog, "askedField")
        compare(field.problem, "That was not the passphrase of this key.")
        verify(field.input.Accessible.description.includes("That was not"))
        keyClick("o")
        compare(field.problem, "")
    }
    function test_one_that_is_too_long_stays() {
        const dialog = open(secretMaker, passphrase)
        Asked.longest = 2
        typeIn("oak")
        keyClick(Qt.Key_Return)
        const field = part(dialog, "askedField")
        compare([dialog.visible, field.text, field.problem.length > 0, Asked.calls.length], [true, "oak", true, 0])
        keyClick(Qt.Key_Backspace)
        keyClick(Qt.Key_Return)
        compare(Asked.calls, ["text 5 oa false"])
    }
    function test_a_servers_question_is_framed_and_can_be_answered_with_nothing() {
        const dialog = open(secretMaker, { number: "7", title: "Send an answer?", text: "SSH passes this on:", quote: "<b>Press Enter</b>", field: "Answer",
                                           warning: "Do not type a token.", needsText: false, startsInField: false, yes: "Send" })
        const quote = part(dialog, "askedQuote")
        compare([quote.text, quote.readOnly, quote.input.textFormat], ["<b>Press Enter</b>", true, TextEdit.PlainText])
        verify(part(dialog, "askedWarning").visible)
        verify(part(dialog, "askedLeave").activeFocus, "a server may have asked it")
        mouseClick(part(dialog, "askedField").input)
        keyClick(Qt.Key_Return)
        tryVerify(() => !dialog.visible)
        compare(Asked.calls, ["text 7  false"])
    }

    function test_the_server_and_the_user_are_told_apart() {
        const dialog = open(secretMaker, password)
        const user = part(dialog, "askedUser")
        compare([part(dialog, "askedSubject").text, user.text, user.textFormat], ["evil.example", "mara@github.com", Text.PlainText])
        verify(user.visible && user.mapToItem(null, 0, 0).y > part(dialog, "askedSubject").mapToItem(null, 0, 0).y)
        verify(!part(open(secretMaker, passphrase), "askedUser").visible)
    }
    function test_a_screen_reader_hears_all_but_what_is_typed() {
        const dialog = open(secretMaker, Object.assign({}, password, { elsewhere: "This is for bow.", hint: "No remote names it." }))
        mouseClick(part(dialog, "askedField").input)
        typeIn("oak")
        const said = dialog.contentItem.parent.Accessible.description
        compare(said, "This is for bow.\nThis server asks:\nevil.example\nYour user there: mara@github.com\nDo not type a token.\nNo remote names it.")
        Asked.elsewhere = ""
        Asked.shownChanged()
        verify(dialog.contentItem.parent.Accessible.description.startsWith("This server asks:"))
    }

    // --- Something to read, and a yes ---

    function test_a_touch_has_nothing_to_answer() {
        const dialog = open(textMaker, touch)
        verify(!part(dialog, "askedYes").visible)
        compare([part(dialog, "askedLeave").text, part(dialog, "askedLeave").activeFocus], ["Close", true])
        // The key was touched.
        Asked.ask(undefined)
        tryVerify(() => !dialog.visible)
        compare(Asked.calls, [])
    }
    function test_a_yes_is_given_only_by_its_own_button() {
        const question = { number: "8", title: "Do you allow this?", text: "SSH asks:", quote: "Use the key?", yes: "Allow" }
        let dialog = open(textMaker, question)
        keyClick(Qt.Key_Return)
        tryVerify(() => !dialog.visible)
        dialog = open(textMaker, question)
        part(dialog, "askedYes").click()
        tryVerify(() => !dialog.visible)
        compare(Asked.calls, ["decline 8", "accept 8"])
    }

    // --- All of them ---

    function test_every_dialog_data() {
        return [{ tag: "host", maker: hostMaker, question: host }, { tag: "secret", maker: secretMaker, question: passphrase }, { tag: "text", maker: textMaker, question: touch }]
    }
    function test_every_dialog(data) {
        const other = Object.assign({}, data.question, { number: "9", subject: "other" })
        // It is named for a screen reader, and what strangers wrote is only text.
        let dialog = open(data.maker, Object.assign({}, data.question, { elsewhere: "This is for <i>bow</i>, not for what is open now." }))
        compare([dialog.contentItem.parent.Accessible.name, dialog.contentItem.parent.Accessible.role], [data.question.title, Accessible.Dialog])
        verify(part(dialog, "askedElsewhere").visible)
        for (const name of ["askedElsewhere", "askedSubject"])
            compare(part(dialog, name).textFormat, Text.PlainText)
        // Another repository is open now, and it is the one this is about.
        Asked.elsewhere = ""
        Asked.shownChanged()
        verify(!part(dialog, "askedElsewhere").visible && dialog.visible)
        // Nobody waits any more, and another one is asked: this closes and answers neither.
        Asked.ask(other)
        tryVerify(() => !dialog.visible)
        compare([part(dialog, "askedSubject").text, Asked.calls.length], [data.question.subject, 0])
        // It was over before the dialog was there.
        Asked.ask(undefined)
        dialog = createTemporaryObject(data.maker, testCase, { start: "9" })
        dialog.show(false)
        tryVerify(() => !dialog.visible)
        compare(Asked.calls, [])
    }
    function test_it_lies_over_the_clone_which_stays() {
        const window = createTemporaryObject(mainMaker, null)
        tryVerify(() => window.visible)
        const place = findChild(window.contentItem, "windowBody").dialogPlace
        Repository.want("clone-repository", "")
        tryVerify(() => place.current?.opened ?? false)
        const clone = place.current
        for (const [name, question] of [["asked-host", host], ["asked-secret", passphrase], ["asked-text", touch]]) {
            Asked.ask(question)
            Repository.want(name, question.number)
            tryVerify(() => place.current !== clone && place.current.opened, 5000, name)
            compare([place.current.title, clone.visible], [question.title, true])
            Asked.ask(undefined)
            tryVerify(() => place.current === clone, 5000, name)
            verify(clone.opened)
        }
    }
}
