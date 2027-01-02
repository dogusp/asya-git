pragma Singleton

import QtQuick

// Stands in for the bridge's Accounts.
QtObject {
    property list<string> keys: []
    property list<string> logins: []
    property list<string> servers: []

    signal shownChanged()

    function signOut(key: string) { signedOut = [...signedOut, key] }

    function hidesGroups(key: string): bool { return key.endsWith("@github.com") }
    function openGroups(key: string) { groupsOpened = [...groupsOpened, key] }

    // Of the stand-in only.
    property var groupsOpened: []
    property var signedOut: []
    function signIn(login: string, server: string) {
        logins = [...logins, login]
        servers = [...servers, server]
        keys = [...keys, login + "@" + server]
        shownChanged()
    }
    function forget(key: string) {
        const at = keys.indexOf(key)
        logins = logins.filter((_, index) => index !== at)
        servers = servers.filter((_, index) => index !== at)
        keys = keys.filter((_, index) => index !== at)
        shownChanged()
    }
    function reset() {
        signedOut = []
        groupsOpened = []
        keys = []
        logins = []
        servers = []
    }
}
