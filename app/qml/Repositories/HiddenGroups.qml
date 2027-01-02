import QtQuick
import AsyaForGit

// GitHub leaves out what belongs to an organization until that has allowed Asya for Git, and says so in no answer. So this stands below every list
// that can lack something for it, with the way to the page where it is allowed.
Column {
    id: hidden

    property string account
    property bool opened: false
    readonly property bool needed: account.length > 0 && Accounts.hidesGroups(account)
    readonly property bool inFront: Application.state === Qt.ApplicationActive

    // The user was at that page, so there may be more now.
    signal cameBack()


    function back() {
        if (!opened)
            return
        opened = false
        cameBack()
    }

    spacing: Theme.space4
    onAccountChanged: opened = false
    onInFrontChanged: if (inFront) back()

    Label {
        objectName: "hiddenGroupsText"
        width: parent.width
        textStyle: Label.Md
        tone: Label.Muted
        text: "Is an organization missing? GitHub shows its repositories only after it has allowed Asya for Git."
        wrapMode: Text.Wrap
    }
    LinkButton {
        objectName: "hiddenGroupsOpen"
        small: true
        leaves: true
        text: "Allow an organization"
        onClicked: {
            hidden.opened = true
            Accounts.openGroups(hidden.account)
        }
    }
}
