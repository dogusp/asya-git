import QtQuick
import AsyaForGit

// "About Asya for Git": the version, and the licences.
Dialog {
    id: dialog

    property string start

    title: "About Asya for Git"
    preferredWidth: Theme.dialogWide
    defaultButton: leave

    AboutApp { id: about }

    Label {
        objectName: "aboutVersion"
        width: parent.width
        weight: Theme.weightMedium
        text: "Version " + about.version
    }
    Flow {
        width: parent.width
        spacing: Theme.space12

        Button { objectName: "aboutLook"; text: "Look for a newer version"; enabled: !about.looking; reason: "Looking…"; onClicked: about.lookNow() }
        Button { objectName: "aboutNewer"; text: "Open its page"; visible: about.newer; onClicked: about.openNewer() }
    }
    Label {
        id: news

        objectName: "aboutNews"
        width: parent.width
        visible: text.length > 0
        wrapMode: Text.Wrap
        text: about.news
        onTextChanged: () => { if (news.text.length > 0) news.Accessible.announce(news.text) }
    }
    Label {
        width: parent.width
        wrapMode: Text.Wrap
        tone: Label.Soft
        text: "A Git client for Linux, Windows and macOS. It is free software: you may use, study, share and change it under the GNU General Public License, version 3 or later. It comes without any warranty."
    }
    LinkButton { objectName: "aboutSource"; text: "Source code"; leaves: true; onClicked: about.openSource() }
    SelectField {
        id: licence

        objectName: "aboutLicence"
        width: parent.width
        label: "Licences"
        choices: about.licences.map(text => ({ text: text }))
        currentIndex: 0
        onAsked: (index) => currentIndex = index
    }
    TextArea {
        objectName: "aboutText"
        width: parent.width
        name: "Text of the licence"
        readOnly: true
        mono: true
        lines: 10
        text: about.text(licence.currentIndex)
    }

    buttons: [
        Button { id: leave; objectName: "aboutClose"; kind: Button.Primary; text: "Close"; onClicked: dialog.close() }
    ]
}
