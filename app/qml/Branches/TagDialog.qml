import QtQuick
import AsyaForGit

// A tag on the commit whose id is `start`.
Dialog {
    id: dialog

    property string start

    ofRepository: true
    locked: form.busy
    title: "Create a tag"
    defaultButton: done
    initialFocusItem: named.input
    problem: form.problem
    Component.onCompleted: form.begin("tag", start)

    readonly property GitForm form: GitForm {
        onFinished: dialog.close()
    }

    TextField {
        id: named

        objectName: "tagName"
        width: parent.width
        label: "Name"
        placeholder: "v1.0.0"
        note: dialog.form.becomes.length > 0 ? dialog.form.becomes : dialog.form.about
        problem: dialog.form.nameProblem
        onEdited: dialog.form.check(text)
    }
    TextArea {
        id: message

        objectName: "tagMessage"
        width: parent.width
        label: "Message"
        placeholder: "What is in it, if you like"
    }
    Label {
        objectName: "tagKnown"
        width: parent.width
        visible: dialog.form.known.length > 0
        textStyle: Label.Md
        tone: Label.Muted
        maximumLineCount: 3
        elide: Text.ElideRight
        wrapMode: Text.Wrap
        text: "There are already: " + dialog.form.known.slice(-30).reverse().join(", ")
    }

    buttons: [
        Button { objectName: "tagCancel"; text: "Cancel"; enabled: !dialog.form.busy; onClicked: dialog.close() },
        Button {
            id: done

            objectName: "tagDone"
            kind: Button.Primary
            enabled: dialog.form.ready && !dialog.form.busy
            reason: dialog.form.busy ? "It is being done" : "Type a name first"
            text: "Create"
            onClicked: dialog.form.submit(message.text, "", false)
        }
    ]
}
