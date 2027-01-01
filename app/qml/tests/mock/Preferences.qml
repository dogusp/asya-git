pragma Singleton

import QtQuick

// Stands in for the bridge's Preferences.
QtObject {
    property var values: usual()

    signal shownChanged()

    function set(name: string, value: int) { values = Object.assign({}, values, { [name]: value }) }

    // Of the stand-in only.
    function usual(): var { return { theme: 0, accent: 1, textSize: 100, tabWidth: 8, notifications: 1, notifyChecks: 1 } }
    function reset() { values = usual() }
}
