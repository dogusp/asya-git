import QtQuick

// Stands in for the bridge's RepositoryList.
ListModel {
    id: model

    property string found: "3 repositories"
    property bool filtered: false
    property int first: 1

    function filter(text: string) {
        filtered = text.length > 0
        for (let row = count - 1; row >= 0; --row) {
            if (!get(row).name.includes(text))
                remove(row)
        }
        first = count > 0 ? 0 : -1
        found = count + " found"
    }
    function startingWith(letters: string, from: int): int { return -1 }

    ListElement { key: "3"; group: "github.com/harbour"; name: "anchor"; folder: "/boats/anchor"; address: ""; missing: true; opened: false; changed: false; ahead: 0; behind: 0; spoken: "anchor, its folder is missing" }
    ListElement { key: "1"; group: "github.com/harbour"; name: "lamp"; folder: "/boats/lamp"; address: ""; missing: false; opened: true; changed: true; ahead: 2; behind: 1; spoken: "lamp, open now" }
    ListElement { key: "2"; group: "On this computer"; name: "bow"; folder: "/boats/bow"; address: ""; missing: false; opened: false; changed: false; ahead: 0; behind: 0; spoken: "bow" }
}
