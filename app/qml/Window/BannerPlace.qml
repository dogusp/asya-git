import QtQuick
import AsyaForGit

// The one banner, from what Rust has to tell.
Banner {
    visible: text.length > 0
    height: visible ? implicitHeight : 0
    kind: Notices.bannerKind
    text: Notices.bannerText
    action: Notices.bannerAction
    onActed: Notices.actOnBanner()
    onClosed: Notices.closeBanner()
}
