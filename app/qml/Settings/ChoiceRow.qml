import QtQuick
import AsyaForGit

// A choice of the settings. `key` is its name in Preferences, `choices` the words in the order of its values, or `values` says which each is.
SettingRow {
    id: row

    required property string key
    required property list<string> choices
    property list<int> values: []
    readonly property int value: Preferences.values[key] ?? 0

    width: parent?.width ?? implicitWidth

    SelectField {
        objectName: row.key
        name: row.title
        choices: row.choices.map(text => ({ text: text }))
        // One that is not in the list, as the size of text after a step by key, is shown as it is.
        placeholder: String(row.value)
        currentIndex: row.values.length > 0 ? row.values.indexOf(row.value) : row.value
        onAsked: (index) => Preferences.set(row.key, row.values.length > 0 ? row.values[index] : index)
    }
}
