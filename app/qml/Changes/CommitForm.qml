pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Templates as T
import AsyaForGit

// The box for the next commit: message, co-authors, options, what to know before, and the button; under it the last commit with "Undo" while it is
// nowhere but here. While a merge or the like waits, the button goes on with that. In a low window it scrolls, all but the button.
FocusScope {
    id: form

    // How high it may get.
    property real mostHeight: implicitHeight
    // How many included files the filter of the list hides.
    property int hidden: 0
    property bool addingCoAuthor: false

    function focusSummary() {
        summary.input.forceActiveFocus(Qt.ShortcutFocusReason)
    }
    function typed() {
        CommitBox.typed(summary.text, description.text)
    }
    // Something waits for files to be solved: that is the next step, and its dialog the way there.
    readonly property bool solving: CommitBox.waiting && CheckedOut.stuck.length > 0

    function commit() {
        if (solving) {
            Repository.want("solve-conflicts", "")
            return
        }
        if (CommitBox.reason.length > 0)
            return
        // Somebody who was typed and not added would be missing in the commit, and nobody would be told.
        if (addingCoAuthor && person.text.trim().length > 0) {
            addCoAuthor()
            if (person.problem.length > 0) {
                person.input.forceActiveFocus(Qt.OtherFocusReason)
                return
            }
        }
        CommitBox.commit(hidden)
    }
    function takeKey(event: var) {
        const enter = event.key === Qt.Key_Return || event.key === Qt.Key_Enter
        event.accepted = enter && (event.modifiers & Qt.ControlModifier) !== 0
        if (event.accepted && !event.isAutoRepeat)
            commit()
    }
    function addCoAuthor() {
        const problem = CommitBox.addCoAuthor(person.text)
        person.problem = problem
        if (problem.length === 0)
            person.text = ""
    }

    implicitHeight: edge.height + fields.height + foot.height
    height: Math.min(implicitHeight, Math.max(foot.height, mostHeight))

    Connections {
        target: CommitBox

        function onFilled(words, more) {
            if (summary.text !== words)
                summary.text = words
            if (description.text !== more)
                description.text = more
        }
        // Who was only typed is not for the next repository.
        function onAnother() {
            person.text = ""
            person.problem = ""
            form.addingCoAuthor = false
            Mentions.leave()
        }
    }
    Component.onCompleted: CommitBox.fill()

    Suggestions {
        id: suggestions

        input: [summary.input, description.input, person.input].find(one => one.activeFocus) ?? null
        forCoAuthor: input === person.input
        onTaken: forCoAuthor ? person.problem = "" : form.typed()
    }

    Keys.onPressed: (event) => takeKey(event)

    Rectangle {
        anchors.fill: parent
        color: Theme.window
    }
    Rectangle {
        id: edge

        width: parent.width
        height: Theme.borderWidth
        color: Theme.border
    }
    Flickable {
        id: flick

        anchors { left: parent.left; right: parent.right; top: edge.bottom; bottom: foot.top }
        contentHeight: fields.height
        boundsBehavior: Flickable.StopAtBounds
        acceptedButtons: Qt.NoButton
        clip: contentHeight > height

        T.ScrollBar.vertical: ScrollBar {}

        Column {
            id: fields

            x: Theme.space12
            width: flick.width - 2 * Theme.space12
            topPadding: Theme.space10
            bottomPadding: Theme.space10
            spacing: Theme.space8

            Item {
                width: parent.width
                height: summary.height

                Avatar {
                    id: face

                    anchors.verticalCenter: parent.verticalCenter
                    person: CommitBox.author
                    picture: CommitBox.authorPicture
                }
                TextField {
                    id: summary

                    objectName: "commitSummary"
                    anchors { left: face.right; leftMargin: Theme.space8; right: parent.right }
                    focus: true
                    name: "Summary of the commit"
                    placeholder: CommitBox.suggested.length > 0 ? CommitBox.suggested : "Summary (required)"
                    keysFirst: [suggestions]
                    onEdited: form.typed()
                }
            }
            TextArea {
                id: description

                objectName: "commitDescription"
                width: parent.width
                name: "Description of the commit"
                placeholder: "Description"
                onEdited: form.typed()
                keysFirst: [suggestions]
                onSubmitted: form.commit()
            }
            Repeater {
                model: CommitBox.coAuthors

                delegate: Item {
                    id: author

                    required property int index
                    required property string modelData

                    width: parent?.width ?? 0
                    height: Theme.iconButtonTarget

                    Label {
                        anchors { left: parent.left; right: leave.left; verticalCenter: parent.verticalCenter }
                        textStyle: Label.Sm
                        text: "With " + author.modelData
                        elide: Text.ElideRight
                    }
                    IconButton {
                        id: leave

                        objectName: "coAuthorRemove" + author.index
                        anchors { right: parent.right; verticalCenter: parent.verticalCenter }
                        glyph: "close"
                        text: "Take out " + author.modelData
                        onClicked: CommitBox.removeCoAuthor(author.index)
                    }
                }
            }
            TextField {
                id: person

                objectName: "coAuthorField"
                width: parent.width
                visible: form.addingCoAuthor
                name: "Co-author"
                placeholder: "Name <address>, or @ to look for somebody"
                keysFirst: [suggestions]
                note: "Enter adds somebody to the commit"
                onEdited: problem = ""
                onAccepted: form.addCoAuthor()
            }
            Row {
                spacing: Theme.space4

                IconButton {
                    objectName: "coAuthorAdd"
                    glyph: "add-person"
                    text: form.addingCoAuthor ? "Hide the field for co-authors" : "Add co-authors"
                    active: form.addingCoAuthor
                    enabled: !CommitBox.waiting
                    onClicked: {
                        form.addingCoAuthor = !form.addingCoAuthor
                        if (form.addingCoAuthor)
                            person.input.forceActiveFocus(Qt.OtherFocusReason)
                    }
                }
                IconButton {
                    id: options

                    objectName: "commitOptions"
                    readonly property bool any: CommitBox.amending || CommitBox.withoutHooks || CommitBox.signOff || CommitBox.empty

                    glyph: "options"
                    text: any ? "Options of the commit: some are on" : "Options of the commit"
                    active: any
                    onClicked: {
                        choices.active = true
                        const menu = choices.item as Menu
                        menu.openAt(options, 0, options.height, visualFocus)
                    }
                    Loader {
                        id: choices

                        active: false
                        sourceComponent: Menu {
                            title: "Options of the commit"

                            MenuItem {
                                objectName: "optionAmend"
                                text: "Change the last commit"
                                markable: true
                                marked: CommitBox.amending
                                enabled: CommitBox.canAmend
                                reason: CommitBox.waiting ? "Something else waits to be finished first" : "There is no commit yet"
                                onTriggered: CommitBox.setOption("amend", !CommitBox.amending)
                            }
                            MenuItem { text: "Leave out hooks"; markable: true; marked: CommitBox.withoutHooks; onTriggered: CommitBox.setOption("without-hooks", !CommitBox.withoutHooks) }
                            MenuItem { text: "Sign off"; markable: true; marked: CommitBox.signOff; onTriggered: CommitBox.setOption("sign-off", !CommitBox.signOff) }
                            MenuItem { text: "Allow an empty commit"; markable: true; marked: CommitBox.empty; onTriggered: CommitBox.setOption("empty", !CommitBox.empty) }
                        }
                    }
                }
            }
            TextArea {
                objectName: "hookLines"
                width: parent.width
                visible: CommitBox.hookLines.length > 0
                label: CommitBox.hookRuns ? "The hooks say" : "The hooks said, and the commit was not made"
                readOnly: true
                mono: true
                text: CommitBox.hookLines.join("\n")
                // The newest line is in sight while they run.
                onEdited: input.cursorPosition = input.length
            }
            Repeater {
                model: CommitBox.warnings

                delegate: Note {
                    required property string modelData
                    required property int index

                    objectName: "commitWarning" + index
                    width: parent?.width ?? 0
                    kind: Note.Warning
                    text: modelData
                }
            }
            Button {
                objectName: "commitIdentity"
                visible: CommitBox.noIdentity || CommitBox.unknownAddress
                small: true
                text: CommitBox.noIdentity ? "Set name and email…" : "Use another address…"
                onClicked: Repository.want("set-identity", "")
            }
        }
    }

    Column {
        id: foot

        anchors { left: parent.left; leftMargin: Theme.space12; right: parent.right; rightMargin: Theme.space12; bottom: parent.bottom }
        bottomPadding: Theme.space10
        spacing: Theme.space8

        Button {
            objectName: "commitButton"
            width: parent.width
            kind: Button.Primary
            text: form.solving ? "Solve conflicts…" : CommitBox.words
            subject: form.solving ? "" : CommitBox.branch
            keys: "Ctrl+Return"
            enabled: form.solving || CommitBox.reason.length === 0
            reason: CommitBox.reason
            onClicked: form.commit()
        }
        Button {
            objectName: "commitGiveUp"
            width: parent.width
            visible: CommitBox.waiting
            text: "Give it up…"
            onClicked: CommitBox.giveUp()
        }
        Item {
            objectName: "lastCommit"
            width: parent.width
            height: Math.max(words.height, undo.height)
            visible: CommitBox.lastSummary.length > 0 && !CommitBox.amending

            Column {
                id: words

                anchors { left: parent.left; right: undo.left; rightMargin: Theme.space8; verticalCenter: parent.verticalCenter }

                Label {
                    width: parent.width
                    textStyle: Label.Sm
                    tone: Label.Muted
                    text: "Committed " + CommitBox.lastWhen
                    elide: Text.ElideRight
                }
                Label {
                    objectName: "lastSummary"
                    width: parent.width
                    textStyle: Label.Sm
                    text: CommitBox.lastSummary
                    elide: Text.ElideRight
                }
            }
            Button {
                id: undo

                objectName: "commitUndo"
                anchors { right: parent.right; verticalCenter: parent.verticalCenter }
                small: true
                text: "Undo"
                onClicked: CommitBox.undo()
                Accessible.description: "Undoes the commit " + CommitBox.lastSummary
            }
        }
    }

    Accessible.role: Accessible.Grouping
    Accessible.name: "Next commit"
}
