import QtQuick
import AsyaForGit

// A switch of the settings. `key` is its name in Preferences.
SettingRow {
    id: row

    required property string key
    readonly property bool on: Preferences.values[key] === 1

    width: parent?.width ?? implicitWidth
    onWordsClicked: if (enabled) control.click()

    Switch {
        id: control

        objectName: row.key
        on: row.on
        spoken: row.title
        note: row.note
        onAsked: (on) => Preferences.set(row.key, on ? 1 : 0)
    }
}
