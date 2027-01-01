import QtQuick
import AsyaForGit

// "Create a repository". `start` is a folder that is to become one, or empty.
Dialog {
    id: dialog

    property string start
    readonly property string target: maker.target(named.text, parentFolder.text)

    function create() {
        maker.create(named.text, about.text, parentFolder.text, readme.checkState === CheckBox.On, ignore.currentIndex, licence.currentIndex)
    }

    title: "Create a repository"
    defaultButton: existing.visible ? existing : make
    initialFocusItem: named.input
    problem: maker.problem
    // While it writes there is nothing to go back to; it takes a moment.
    locked: maker.busy
    Component.onCompleted: {
        // Its last part is the name, and the rest is where it stands.
        const at = start.replace(/[\/\\]+$/, "")
        const cut = Math.max(at.lastIndexOf("/"), at.lastIndexOf("\\"))
        named.text = cut >= 0 ? at.slice(cut + 1) : ""
        parentFolder.text = cut > 0 ? at.slice(0, /^[A-Za-z]:$/.test(at.slice(0, cut)) ? cut + 1 : cut) : cut === 0 ? "/" : maker.usualFolder
    }

    readonly property RepositoryMaker maker: RepositoryMaker {
        onFinished: dialog.close()
    }

    TextField {
        id: named

        objectName: "createName"
        width: parent.width
        label: "Name"
        problem: dialog.maker.nameProblem
        onEdited: dialog.maker.forget()
    }
    TextField {
        id: about

        objectName: "createAbout"
        width: parent.width
        label: "Description"
        placeholder: "What it is about, if you like"
    }
    FolderField {
        id: parentFolder

        objectName: "createFolder"
        width: parent.width
        label: "Where"
        title: "Choose where the repository goes"
        problem: dialog.maker.folderProblem
        onEdited: dialog.maker.forget()
    }
    CheckBox {
        id: readme

        objectName: "createReadme"
        text: "Begin with a README"
        note: "A file that says what the repository is. Services show it on its page."
        onAsked: (on) => checkState = on ? CheckBox.On : CheckBox.Off
    }
    Row {
        width: parent.width
        spacing: Theme.space12

        SelectField {
            id: ignore

            objectName: "createIgnore"
            width: (parent.width - parent.spacing) / 2
            label: "Ignore files of"
            choices: dialog.maker.ignores.map(text => ({ text: text }))
            currentIndex: 0
            onAsked: (index) => currentIndex = index
        }
        SelectField {
            id: licence

            objectName: "createLicence"
            width: (parent.width - parent.spacing) / 2
            label: "Licence"
            choices: dialog.maker.licences.map(text => ({ text: text }))
            currentIndex: 0
            onAsked: (index) => currentIndex = index
        }
    }
    Label {
        objectName: "createTarget"
        width: parent.width
        visible: dialog.target.length > 0
        textStyle: Label.Md
        tone: Label.Muted
        text: "It will be created in " + dialog.target + ", with a first commit."
        wrapMode: Text.WrapAtWordBoundaryOrAnywhere
    }

    buttons: [
        Button { objectName: "createCancel"; text: "Cancel"; enabled: !dialog.maker.busy; onClicked: dialog.close() },
        Button {
            id: existing

            objectName: "createExisting"
            visible: dialog.maker.existing.length > 0
            kind: Button.Primary
            text: "Add it instead"
            onClicked: {
                const at = dialog.maker.existing
                dialog.close()
                Repository.want("add-repository", at)
            }
        },
        Button {
            id: make

            objectName: "createCreate"
            visible: !existing.visible
            kind: Button.Primary
            enabled: !dialog.maker.busy
            text: dialog.maker.busy ? "Creating…" : "Create"
            onClicked: dialog.create()
        }
    ]
}
