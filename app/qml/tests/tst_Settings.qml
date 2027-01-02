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
        waitForPolish(testCase.Window.window)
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

    function test_a_command_is_kept_when_esc_closes_the_settings() {
        const dialog = open(settingsMaker, "integrations")
        part(dialog, "editorChoice").asked(2)
        const choice = part(dialog, "editorSetting").program
        typeInto(part(dialog, "editorProgram"), Qt.Key_K)
        compare(choice.kept, [])
        keyClick(Qt.Key_Escape)
        compare(choice.kept, ["k", "%TARGET_PATH%"])
        tryCompare(dialog, "opened", false)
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

    function test_git_is_chosen_with_the_dialog_of_the_system() {
        const dialog = open(settingsMaker, "git")
        const choose = part(dialog, "gitChoose")
        verify(choose.visible)
        compare(choose.Accessible.name, "Choose the Git program")
        choose.forceActiveFocus(Qt.TabFocusReason)
        keyClick(Qt.Key_Space)
        compare([part(dialog, "gitProgram").text, part(dialog, "gitProgram").problem], ["/boats/git", ""])
        verify(part(dialog, "gitUsual").visible, "it was tried and is used")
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
        compare(part(dialog, "newRemoteName").text, "upstream", "it stays until the remote is there")
        dialog.settings.remoteAdded("upstream")
        compare(part(dialog, "newRemoteName").text, "")
        compare(part(dialog, "newRemoteAddress").text, "")
    }

    function typeInto(field, key) {
        field.input.forceActiveFocus(Qt.TabFocusReason)
        field.input.cursorPosition = field.input.length
        keyClick(key)
    }
    function test_news_of_the_repository_leave_what_is_typed() {
        const dialog = open(repositoryMaker, "identity")
        part(dialog, "identityChoice").asked(1)
        const name = part(dialog, "ownName")
        typeInto(name, Qt.Key_X)
        compare(name.text, "Mara Lindx")
        part(dialog, "ownEmail").input.forceActiveFocus(Qt.TabFocusReason)
        dialog.settings.name = "Ilse Ek"
        dialog.settings.email = "ilse@example.org"
        compare(name.text, "Mara Lindx", "typed, and nobody saved it yet")
        compare(part(dialog, "ownEmail").text, "ilse@example.org", "nobody typed here")
        part(dialog, "identityChoice").asked(0)
        compare(name.text, "Ilse Ek", "given up")
    }
    function test_an_address_that_is_typed_outlives_another_list() {
        const dialog = open(repositoryMaker, "remotes")
        typeInto(part(dialog, "remoteAddress"), Qt.Key_X)
        dialog.settings.addresses = ["https://git.example/mara/longer-bow", "https://git.example/boats/bow"]
        dialog.settings.remotes = ["origin", "upstream"]
        tryVerify(() => findChild(dialog.contentItem, "remoteAddress")?.text === "https://git.example/mara/longer-bowx")
    }
    function test_what_was_ignored_leaves_the_field() {
        const dialog = open(repositoryMaker, "ignored")
        const pattern = part(dialog, "ignorePattern")
        pattern.text = "*.log"
        part(dialog, "ignoreAdd").click()
        compare(dialog.settings.asked, ["ignore *.log"])
        compare(pattern.text, "*.log")
        dialog.settings.ignoredAdded("*.log")
        compare(pattern.text, "")
    }
    function test_a_git_that_is_refused_stays_to_be_mended() {
        const dialog = open(settingsMaker, "git")
        const line = part(dialog, "gitProgram")
        for (const key of [Qt.Key_Slash, Qt.Key_O])
            typeInto(line, key)
        part(dialog, "gitUse").click()
        verify(line.problem.length > 0)
        compare(line.text, "/o")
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
