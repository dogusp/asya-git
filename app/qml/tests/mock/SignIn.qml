import QtQuick

// Stands in for the bridge's SignIn.
QtObject {
    property string step: "choose"
    property string form: ""
    property bool needsSecret: false
    property string server: ""
    property string code: ""
    property string address: ""
    property bool browserOpen: false
    property string problem: ""
    property string addressProblem: ""
    property string idProblem: ""
    property string secretProblem: ""
    property string account: ""
    property bool untilExit: false

    function offers(service: string): bool { return Shell.offered.includes(service) }
    function begin(service: string) { note("begin " + service) }
    function showForm(service: string) {
        form = service
        needsSecret = service === "bitbucket-data-center"
        step = "form"
    }
    function beginOwn(address: string, id: string, secret: string) { note("own " + address + " " + id + " " + secret) }
    function beginAgain(account: string) { note("again " + account) }
    function retry() { note("retry") }
    function openBrowser() {
        note("browser")
        browserOpen = true
    }
    function back() {
        note("back")
        step = "choose"
    }
    function callback(address: string): string { return form === "gitlab" && address.length > 0 ? "http://127.0.0.1:28417/own" : "" }

    // Of the stand-in only.
    property var calls: []
    function note(call: string) { calls = [...calls, call] }
}
