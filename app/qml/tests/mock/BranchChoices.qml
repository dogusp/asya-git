import QtQuick

// Stands in for the bridge's BranchChoices. It filters at once, as that does.
ListModel {
    id: model

    property bool localOnly: false

    function filter(text: string) {
        asked = [...asked, "filter " + text]
        fill(text)
    }
    function choose(reference: string) { asked = [...asked, "choose " + reference] }
    function cherryPick(reference: string, commits: string) { asked = [...asked, "pick " + reference + " " + commits] }

    // Of the stand-in only.
    property var asked: []
    function fill(text: string) {
        clear()
        for (const [group, name] of [["Default branch", "trunk"], ["Other", "bow"], ["Other", "stern"]]) {
            if (name.includes(text))
                append({ group: group, name: name, when: "1 day ago", reference: "refs/heads/" + name })
        }
    }

    Component.onCompleted: fill("")
}
