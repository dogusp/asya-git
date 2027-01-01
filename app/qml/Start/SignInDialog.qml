import QtQuick
import AsyaForGit

// "Sign in", from a menu, a banner or another dialog. `start` is the account that has to sign in again, or empty for a new one.
Dialog {
    id: dialog

    property string start

    title: start.length > 0 ? "Sign in again" : "Sign in"
    preferredWidth: Theme.dialogNarrow
    initialFocusItem: steps
    Component.onCompleted: if (start.length > 0) steps.session.beginAgain(start)

    Label {
        width: parent.width
        visible: dialog.start.length > 0
        tone: Label.Soft
        text: "The sign-in you had does not count any more. Your repositories and changes are all still here."
        wrapMode: Text.Wrap
    }
    SignInSteps {
        id: steps

        objectName: "signInSteps"
        width: parent.width
        onFinished: dialog.close()
    }
}
