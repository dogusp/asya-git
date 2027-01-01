import QtQuick
import QtTest
import AsyaForGit

// The settings of the app and of a repository, and About.
TestCase {
    id: testCase

    name: "Settings"
    width: 1000
    height: 760
    visible: true
    when: windowShown

    property var wanted: []

    function init() {
        wanted = []
    }
    function cleanup() {
        Preferences.reset()
        Accounts.reset()
        Repository.reset()
    }

    Connections {
        target: Repository

        function onWanted(dialog, text) { testCase.wanted.push(dialog + " " + text) }
    }
    Component { id: settingsMaker; SettingsDialog {} }
    Component { id: repositoryMaker; RepositorySettingsDialog {} }
    Component { id: aboutMaker; AboutDialog {} }

    function open(maker, start) {
        const dialog = createTemporaryObject(maker, testCase, { start: start ?? "" })
        verify(dialog)
        dialog.show(true)
        tryCompare(dialog, "opened", true)
        return dialog
    }
    function part(dialog, name) {
        const item = findChild(dialog.contentItem, name)
        verify(item, name)
        return item
    }

    function test_every_page_opens_by_key() {
        for (const maker of [settingsMaker, repositoryMaker]) {
            const dialog = open(maker)
            const names = part(dialog, "settingsPages")
            compare(names.currentIndex, 0)
            for (let index = 0; index < dialog.pages.length; ++index) {
                compare(names.currentIndex, index)
                compare(part(dialog, "settingsPageTitle").text, dialog.pages[index].text)
                verify(part(dialog, "settingsPage").item, dialog.pages[index].key)
                keyClick(Qt.Key_Down)
            }
            dialog.close()
            tryCompare(dialog, "visible", false)
        }
    }

    function test_a_switch_counts_at_once_and_rules_those_under_it() {
        const dialog = open(settingsMaker, "notifications")
        const all = part(dialog, "notifications")
        const checks = part(dialog, "notifyChecks")
        verify(all.on && checks.enabled)
        mouseClick(all)
        compare(Preferences.values.notifications, 0)
        verify(!all.on && !checks.enabled)
    }

    function test_a_choice_has_its_own_value() {
        const dialog = open(settingsMaker, "appearance")
        const size = part(dialog, "textSize")
        compare(size.current.text, "100 %")
        size.asked(4)
        compare(Preferences.values.textSize, 150)
        Preferences.set("textSize", 130)
        compare(size.currentIndex, -1)
        compare(size.placeholder, "130")
    }

    function test_a_command_of_ones_own() {
        const dialog = open(settingsMaker, "integrations")
        const program = part(dialog, "editorProgram")
        verify(!program.visible)
        part(dialog, "editorChoice").asked(2)
        verify(program.visible)
        compare(part(dialog, "editorArguments").text, "%TARGET_PATH%")
    }

    function test_git_is_tried_before_it_is_used() {
        const dialog = open(settingsMaker, "git")
        const line = part(dialog, "gitProgram")
        const use = part(dialog, "gitUse")
        verify(!use.enabled)
        line.text = "/boats/oar"
        use.click()
        verify(line.problem.length > 0)
        line.text = "/boats/git"
        use.click()
        compare(line.problem, "")
        verify(part(dialog, "gitUsual").visible)
    }

    function test_accounts_come_and_go() {
        Accounts.signIn("mara", "git.example")
        const dialog = open(settingsMaker, "accounts")
        part(dialog, "signOut").click()
        compare(Accounts.signedOut, ["mara@git.example"])
        part(dialog, "addAccount").click()
        compare(wanted, ["sign-in "])
    }

    function test_remotes_of_a_repository() {
        const dialog = open(repositoryMaker, "remotes")
        const change = part(dialog, "remoteChange")
        verify(!change.enabled)
        part(dialog, "remoteAddress").text = "https://git.example/mara/bow"
        change.click()
        part(dialog, "remoteRemove").click()
        part(dialog, "newRemoteName").text = "upstream"
        part(dialog, "newRemoteAddress").text = "https://git.example/boats/bow"
        part(dialog, "remoteAdd").click()
        compare(dialog.settings.asked, ["remote origin https://git.example/mara/bow false", "remove origin", "remote upstream https://git.example/boats/bow true"])
        compare(part(dialog, "newRemoteName").text, "")
    }

    function test_a_name_for_one_repository() {
        const dialog = open(repositoryMaker, "identity")
        const save = part(dialog, "ownSave")
        verify(!save.enabled)
        part(dialog, "identityChoice").asked(1)
        verify(save.enabled)
        part(dialog, "ownName").text = "Mara"
        save.click()
        compare(dialog.settings.asked, ["identity Mara mara@example.org"])
    }

    function test_about_shows_each_licence() {
        const dialog = open(aboutMaker)
        compare(part(dialog, "aboutVersion").text, "Version 1.0.0")
        compare(part(dialog, "aboutText").text, "Text of One")
        verify(!part(dialog, "aboutNewer").visible)
        part(dialog, "aboutLook").click()
        verify(part(dialog, "aboutNewer").visible && part(dialog, "aboutNews").visible)
        part(dialog, "aboutLicence").asked(1)
        compare(part(dialog, "aboutText").text, "Text of Two")
    }
}
