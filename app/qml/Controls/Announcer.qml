import QtQuick
import AsyaForGit

// Says to a screen reader what changed without a key of the user: a push that ended, a check that failed. One for the window.
Item {
    id: announcer

    // What was said; for whoever tests it.
    signal said(string text, bool urgent)

    function say(text: string, urgent: bool) {
        if (text.length === 0)
            return
        Accessible.announce(text, urgent ? Accessible.Assertive : Accessible.Polite)
        said(text, urgent)
    }

    Accessible.role: Accessible.Notification
    Accessible.name: "Announcements"
}
