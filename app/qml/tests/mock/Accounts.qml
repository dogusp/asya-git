pragma Singleton

import QtQuick

// Stands in for the bridge's Accounts.
QtObject {
    property list<string> keys: []
    property list<string> logins: []
    property list<string> servers: []

    signal shownChanged()

    // Of the stand-in only.
    function signIn(login: string, server: string) {
        logins = [...logins, login]
        servers = [...servers, server]
        keys = [...keys, login + "@" + server]
        shownChanged()
    }
    function reset() {
        keys = []
        logins = []
        servers = []
    }
}
