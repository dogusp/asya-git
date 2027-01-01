pragma ComponentBehavior: Bound

import QtQuick
import AsyaForGit

// Who is signed in where.
Column {
    id: page

    spacing: Theme.space12

    Label {
        width: parent.width
        visible: Accounts.keys.length === 0
        tone: Label.Soft
        wrapMode: Text.Wrap
        text: "Nobody is signed in. Work on this computer needs no account, nor does a remote that your own Git reaches."
    }
    Repeater {
        model: Accounts.keys

        delegate: SettingRow {
            id: row

            required property int index
            required property string modelData

            width: page.width
            title: Accounts.logins[index] ?? ""
            note: Accounts.servers[index] ?? ""

            Row {
                spacing: Theme.space8

                Button {
                    objectName: "signInAgain"
                    text: "Sign in again…"
                    onClicked: Repository.want("sign-in-again", row.modelData)
                    Accessible.description: row.title + ", " + row.note
                }
                Button {
                    objectName: "signOut"
                    text: "Sign out…"
                    onClicked: Accounts.signOut(row.modelData)
                    Accessible.description: row.title + ", " + row.note
                }
            }
        }
    }
    Button {
        objectName: "addAccount"
        text: "Add an account…"
        onClicked: Repository.want("sign-in", "")
    }
    Label {
        width: parent.width
        textStyle: Label.Md
        tone: Label.Muted
        wrapMode: Text.Wrap
        text: "You sign in in your browser. The sign-in is kept in the password store of your system."
    }
}
