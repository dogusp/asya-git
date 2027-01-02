import QtQuick
import QtQuick.Window
import QtTest
import AsyaForGit

// The list of repositories, and the dialogs that add, clone, create, find, rename and remove one, or ask whether it is trusted.
TestCase {
    id: testCase

    name: "Repositories"
    width: 1000
    height: 760
    visible: true
    when: windowShown

    property var wanted: []

    function init() {
        mouseMove(testCase, width - 1, height - 1)
        wanted = []
    }
    function cleanup() {
        Session.reset()
        Commands.reset()
        Repository.reset()
        Accounts.reset()
        Shell.reset()
    }

    Connections {
        target: Repository

        function onWanted(dialog, text) { testCase.wanted.push(dialog + " " + text) }
    }
    Item { id: toolbarButton; width: 280; height: 52 }
    Component { id: foldoutMaker; RepositoriesFoldout { button: toolbarButton } }
    Component { id: addMaker; AddDialog {} }
    Component { id: createMaker; CreateDialog {} }
    Component { id: cloneMaker; CloneDialog {} }
    Component { id: locateMaker; LocateDialog {} }
    Component { id: publishMaker; PublishDialog {} }
    Component { id: removeMaker; RemoveDialog {} }
    Component { id: renameMaker; RenameDialog {} }
    Component { id: trustMaker; TrustDialog {} }

    function open(maker, properties) {
        const made = createTemporaryObject(maker, testCase, properties ?? {})
        verify(made)
        made.show(true)
        tryVerify(() => made.opened)
        return made
    }
    // Popups lie in the overlay, so what is in them is looked for from there.
    function part(popup, name) {
        const found = findChild(popup.contentItem, name) ?? findChild(popup.footer, name)
        verify(found, name)
        return found
    }
    function press(popup, name) { part(popup, name).click() }
    function type(popup, name, text) {
        const field = part(popup, name)
        field.text = text
        field.edited()
    }

    // --- The list ---

    function test_it_lies_in_the_place_of_the_sidebar() {
        const foldout = open(foldoutMaker)
        compare([foldout.x, foldout.y, foldout.width], [0, toolbarButton.height, toolbarButton.width])
        compare(foldout.height, testCase.Window.window.contentItem.height - toolbarButton.height, "down to the foot")
        verify(findChild(foldout.background, "dockedSurface").visible && !findChild(foldout.background, "shadow").visible)
    }

    function test_the_keyboard_opens_what_is_marked() {
        const foldout = open(foldoutMaker)
        const list = part(foldout, "repositoryList")
        compare(list.currentIndex, 1, "it starts on the open one")
        keyClick(Qt.Key_Down)
        keyClick(Qt.Key_Return)
        compare(Repository.calls, ["open 2"])
        tryVerify(() => !foldout.visible)
    }
    function test_typing_filters_and_enter_takes_the_first() {
        const foldout = open(foldoutMaker)
        keyClick("b")
        const list = part(foldout, "repositoryList")
        compare([list.count, list.currentIndex], [1, 0])
        keyClick(Qt.Key_Return)
        compare(Repository.calls, ["open 2"])
    }
    function test_nothing_found_is_said() {
        const foldout = open(foldoutMaker)
        keyClick("x")
        compare(part(foldout, "repositoryList").emptyText, "No repository has this in its name")
        keyClick(Qt.Key_Return)
        compare(Repository.calls, [])
        verify(foldout.visible)
    }
    function test_a_missing_one_leads_to_the_ways_out() {
        open(foldoutMaker)
        keyClick(Qt.Key_Up)
        keyClick(Qt.Key_Return)
        compare([Repository.calls.length, wanted[0]], [0, "locate-repository 3"])
    }
    function test_a_row_tells_everything_to_a_screen_reader() {
        const list = part(open(foldoutMaker), "repositoryList")
        compare(list.view.itemAtIndex(0).Accessible.name, "anchor, its folder is missing")
    }
    function test_the_menu_of_a_row_is_about_that_row() {
        const foldout = open(foldoutMaker)
        const list = part(foldout, "repositoryList")
        list.view.forceActiveFocus(Qt.TabFocusReason)
        keyClick(Qt.Key_End)
        keyClick(Qt.Key_Menu)
        // The first entry has the keyboard: the letter goes to "Remove…".
        keyClick("r")
        keyClick(Qt.Key_Return)
        compare(Repository.calls, ["remove asking 2"])
    }

    function menuOf(row) {
        const foldout = open(foldoutMaker)
        const list = part(foldout, "repositoryList")
        list.view.forceActiveFocus(Qt.TabFocusReason)
        list.goTo(row, ListPane.Only)
        keyClick(Qt.Key_Menu)
        const find = (name) => findChild(list, name) ?? findChild(testCase.Window.window.contentItem, name)
        tryVerify(() => find("repositoryBrowser")?.visible)
        return find
    }
    function test_a_repository_is_shown_in_the_browser() {
        menuOf(1)("repositoryBrowser").click()
        compare(Repository.calls, ["page 1"])
    }
    function test_the_open_one_has_its_settings() {
        Repository.key = "1"
        menuOf(1)("repositorySettings").click()
        compare(Commands.ran, ["repository-settings"])
    }
    function test_settings_are_not_those_of_another_one() {
        Repository.key = "1"
        const entry = menuOf(1)("repositorySettings")
        // Another one was opened while the menu was open.
        Repository.key = "2"
        entry.click()
        compare(Commands.ran, [])
    }
    function test_what_a_row_can_not_do_says_why() {
        const find = menuOf(2)
        verify(!find("repositoryBrowser").enabled && !find("repositorySettings").enabled)
        compare([find("repositoryBrowser").reason, find("repositorySettings").reason], ["This repository is at no service", "Open it first"])
        keyClick(Qt.Key_Escape)
    }

    // --- Add and create ---

    function test_a_repository_is_added_by_its_folder() {
        const dialog = open(addMaker)
        type(dialog, "addFolder", "/boats/lamp")
        keyClick(Qt.Key_Return)
        compare(Repository.calls, ["add /boats/lamp"])
        tryVerify(() => !dialog.visible)
    }
    function test_where_none_is_one_can_be_created() {
        const dialog = open(addMaker, { start: "/boats/raft" })
        compare(Repository.calls, ["add /boats/raft"])
        verify(dialog.problem.length > 0 && !part(dialog, "addAdd").visible)
        press(dialog, "addCreate")
        compare(wanted, ["new-repository /boats/raft"])
    }
    function test_what_is_being_looked_at_is_waited_for() {
        const add = open(addMaker)
        add.finder.busy = true
        verify(add.locked && !part(add, "addCancel").enabled)
        keyClick(Qt.Key_Escape)
        verify(add.visible, "its outcome would be lost")
        add.finder.busy = false
        verify(!add.locked && part(add, "addCancel").enabled)
        add.close()
        const find = open(locateMaker, { start: "1" })
        find.finder.busy = true
        verify(find.locked && !part(find, "locateRemove").enabled && !part(find, "locateClone").enabled)
    }
    function test_a_chosen_folder_is_filled_in() {
        const dialog = open(addMaker, { start: "/boats/raft" })
        press(dialog, "folderChoose")
        compare(part(dialog, "addFolder").text, "/boats/chosen")
        compare(dialog.problem, "", "what was wrong with the other one is over")
    }
    function test_a_folder_becomes_name_and_place() {
        for (const [start, name, place] of [["/boats/Long raft", "Long raft", "/boats"], ["", "", "/boats"]]) {
            const dialog = open(createMaker, { start: start })
            compare([part(dialog, "createName").text, part(dialog, "createFolder").text], [name, place])
            dialog.close()
        }
    }
    function test_a_repository_is_created_as_it_was_chosen() {
        const dialog = open(createMaker)
        type(dialog, "createName", "raft")
        type(dialog, "createAbout", "Wood")
        press(dialog, "createReadme")
        part(dialog, "createIgnore").asked(1)
        part(dialog, "createLicence").asked(1)
        verify(part(dialog, "createTarget").text.includes("/boats/raft"))
        press(dialog, "createCreate")
        compare(Repository.calls, ["create raft Wood /boats true 1 1"])
        tryVerify(() => !dialog.visible)
    }
    function test_one_that_is_there_is_offered_to_be_added() {
        const dialog = open(createMaker, { start: "/boats/lamp" })
        press(dialog, "createCreate")
        verify(dialog.visible && dialog.problem.length > 0)
        press(dialog, "createExisting")
        compare(wanted, ["add-repository /boats/lamp"])
    }

    // --- Clone ---

    function test_an_address_that_was_handed_over_waits_for_the_user() {
        Accounts.signIn("mara", "git.example")
        const dialog = open(cloneMaker, { start: "https://git.example/harbour/lamp" })
        compare(part(dialog, "cloneAddress").text, "https://git.example/harbour/lamp")
        compare(Repository.calls, [], "nothing runs by itself")
        press(dialog, "cloneGo")
        compare(Repository.calls[0].trim(), "clone https://git.example/harbour/lamp /boats")
    }
    function test_without_an_account_there_is_only_the_address() {
        const dialog = open(cloneMaker)
        verify(!part(dialog, "cloneTabs").visible && part(dialog, "cloneAddress").visible)
        verify(!part(dialog, "cloneGo").enabled)
        press(dialog, "cloneSignIn")
        compare(wanted, ["sign-in "])
        Accounts.signIn("mara", "git.example")
        verify(part(dialog, "cloneTabs").visible && part(dialog, "cloneList").visible, "the list is there at once")
    }
    function test_one_of_the_list_is_cloned_with_its_account() {
        Accounts.signIn("mara", "git.example")
        const dialog = open(cloneMaker)
        keyClick(Qt.Key_Down)
        keyClick(Qt.Key_Down)
        keyClick(Qt.Key_Return)
        compare(Repository.calls, ["load mara@git.example", "clone https://git.example/mara/oar /boats mara@git.example"])
        verify(part(dialog, "cloneProgress").visible && !part(dialog, "cloneList").visible)
    }
    function test_a_clone_is_stopped_by_its_button() {
        const dialog = open(cloneMaker, { start: "harbour/lamp" })
        press(dialog, "cloneGo")
        press(dialog, "cloneCancel")
        compare(Repository.calls[1], "stop")
        verify(dialog.visible && !part(dialog, "cloneCancel").enabled)
        compare(part(dialog, "cloneWords").text, "Stopping…")
    }
    function test_what_went_wrong_has_its_ways_out() {
        const dialog = open(cloneMaker, { start: "harbour/lamp" })
        dialog.cloner.problem = "Sign in to git.example to go on."
        dialog.cloner.needsSignIn = true
        press(dialog, "cloneNeedsSignIn")
        compare(wanted, ["sign-in "])
        compare(part(dialog, "cloneAddress").text, "harbour/lamp", "what was typed stays")
    }
    function test_a_list_that_is_not_whole_says_so() {
        Accounts.signIn("mara", "git.example")
        const dialog = open(cloneMaker)
        dialog.remotes.leftOut = 3
        dialog.remotes.problem = "The server can't be reached."
        verify(part(dialog, "cloneLeftOut").visible && part(dialog, "cloneListProblem").visible)
        press(dialog, "cloneListAgain")
        compare(Repository.calls, ["load mara@git.example", "load mara@git.example"])
    }

    function test_an_organization_that_has_to_allow_the_app_is_told_of() {
        Accounts.signIn("mara", "git.example")
        Accounts.signIn("mara", "github.com")
        const dialog = open(cloneMaker)
        const note = part(dialog, "cloneHiddenGroups")
        verify(!note.visible, "nothing is hidden there")
        part(dialog, "cloneTabs").asked(1)
        verify(note.visible)
        note.back()
        compare(Repository.calls.length, 2, "nobody was away")
        press(dialog, "hiddenGroupsOpen")
        compare(Accounts.groupsOpened, ["mara@github.com"])
        note.back()
        compare(Repository.calls, ["load mara@git.example", "load mara@github.com", "load mara@github.com"])
        part(dialog, "cloneTabs").asked(2)
        verify(!note.visible, "an address needs no list")
    }
    function test_publishing_tells_of_such_an_organization_too() {
        Accounts.signIn("mara", "github.com")
        const dialog = open(publishMaker)
        part(dialog, "publishOwner").asked(1)
        press(dialog, "hiddenGroupsOpen")
        part(dialog, "publishHiddenGroups").back()
        compare(part(dialog, "publishOwner").currentIndex, 0, "what is second now may be another one")
        compare(Repository.calls, ["owners mara@github.com", "owners mara@github.com"])
    }

    function test_another_account_leaves_what_was_chosen_to_clone() {
        Accounts.signIn("mara", "git.example")
        Accounts.signIn("lind", "git.example")
        const dialog = open(cloneMaker)
        part(dialog, "cloneTabs").asked(1)
        type(dialog, "cloneFilter", "oar")
        const list = part(dialog, "cloneList")
        list.goTo(1, ListPane.Only)
        dialog.take(list.view.currentItem)
        Accounts.forget("mara@git.example")
        compare([dialog.account, dialog.chosen, part(dialog, "cloneFilter").text], ["lind@git.example", "https://git.example/mara/oar", "oar"])
        compare(part(dialog, "cloneTabs").currentIndex, 0, "its tab moved")
        Accounts.forget("lind@git.example")
        verify(dialog.byAddress && dialog.chosen.length === 0, "no other account is taken instead")
    }

    // --- Publish ---

    function test_it_never_goes_to_another_account_by_itself() {
        Accounts.signIn("mara", "git.example")
        Accounts.signIn("lind", "git.example")
        const dialog = open(publishMaker)
        part(dialog, "publishTabs").asked(1)
        part(dialog, "publishOwner").asked(1)
        dialog.visibility = "public"
        Accounts.forget("mara@git.example")
        compare([dialog.account, part(dialog, "publishOwner").currentIndex, dialog.visibility], ["lind@git.example", 1, "public"])
        Accounts.signIn("mara", "git.example")
        compare(dialog.account, "lind@git.example")
        Accounts.forget("lind@git.example")
        compare(dialog.account, "")
        verify(!part(dialog, "publishPublish").enabled && part(dialog, "publishTabs").visible, "the user says where to")
    }

    function test_it_is_published_privately_unless_the_user_wants_otherwise() {
        Accounts.signIn("mara", "git.example")
        const dialog = open(publishMaker)
        compare(part(dialog, "publishName").text, "lamp")
        keyClick(Qt.Key_Return)
        compare(Repository.calls, ["owners mara@git.example", "publish 0 lamp  private false"])
        verify(part(dialog, "publishBusy").visible)
        press(dialog, "publishCancel")
        compare(Repository.calls[2], "stop")
        dialog.publisher.finished()
        tryVerify(() => !dialog.visible)
    }
    function test_who_sees_it_is_chosen_or_said() {
        Accounts.signIn("mara", "git.example")
        const dialog = open(publishMaker)
        const visibility = part(dialog, "publishVisibility")
        compare(visibility.choices.length, 2)
        dialog.publisher.hasInternal = true
        compare([visibility.choices.length, visibility.currentIndex], [3, 0])
        visibility.asked(2)
        compare(dialog.visibility, "public")
        part(dialog, "publishOwner").asked(1)
        verify(!visibility.visible && part(dialog, "publishAlwaysPublic").visible)
    }
    function test_publishing_needs_a_sign_in() {
        const dialog = open(publishMaker)
        verify(!part(dialog, "publishPublish").visible && !part(dialog, "publishName").visible)
        keyClick(Qt.Key_Return)
        compare(wanted, ["sign-in "])
        Accounts.signIn("mara", "git.example")
        verify(part(dialog, "publishPublish").enabled)
    }

    function test_a_sign_in_that_ended_while_publishing_is_mended_there() {
        Accounts.signIn("mara", "git.example")
        const dialog = open(publishMaker)
        part(dialog, "publishOwner").asked(1)
        dialog.publisher.needsSignIn = true
        dialog.publisher.problem = "Sign in again."
        press(dialog, "publishAgain")
        compare(wanted, ["sign-in-again mara@git.example"])
        const before = Repository.calls.length
        Accounts.shownChanged()
        compare([dialog.problem, dialog.publisher.needsSignIn, Repository.calls.length], ["", false, before])
        compare(part(dialog, "publishOwner").currentIndex, 1, "what was chosen stays")
        verify(!part(dialog, "publishAgain").visible && part(dialog, "publishPublish").enabled)
    }

    // --- One of the list ---

    function test_a_missing_one_is_found_cloned_or_removed() {
        let dialog = open(locateMaker, { start: "1" })
        compare(dialog.title, "Find lamp")
        type(dialog, "locateFolder", "/lake/lamp")
        keyClick(Qt.Key_Return)
        compare(Repository.calls, ["locate 1 /lake/lamp"])
        dialog = open(locateMaker, { start: "1" })
        press(dialog, "locateClone")
        compare(Repository.calls[1], "clone again 1")
        verify(part(dialog, "locateProgress").visible && !part(dialog, "locateFind").visible)
        press(dialog, "locateStop")
        compare(Repository.calls[2], "stop")
        dialog.close()
        dialog = open(locateMaker, { start: "2" })
        verify(!part(dialog, "locateClone").visible, "nobody knows from where")
        press(dialog, "locateRemove")
        compare(Repository.calls[3], "remove 2 false")
    }
    function test_removing_says_what_becomes_of_the_folder() {
        const dialog = open(removeMaker, { start: "1" })
        verify(part(dialog, "removeText").text.includes("stays where it is") && !dialog.trashes)
        press(dialog, "removeTrash")
        verify(part(dialog, "removeText").text.includes("trash") && dialog.trashes)
        press(dialog, "removeRemove")
        compare(Repository.calls, ["remove 1 true"])
    }
    function test_enter_removes_from_the_list_alone() {
        open(removeMaker, { start: "1" })
        keyClick(Qt.Key_Return)
        compare(Repository.calls, ["remove 1 false"])
    }
    function test_another_name() {
        const dialog = open(renameMaker, { start: "1" })
        compare(part(dialog, "renameName").text, "lamp")
        type(dialog, "renameName", "Lighthouse")
        keyClick(Qt.Key_Return)
        compare(Repository.calls, ["rename 1 Lighthouse"])
    }

    // --- Trust ---

    function test_trust_is_given_only_by_its_own_button() {
        Repository.question = 4
        Repository.questionFolder = "/boats/<b>lamp</b>"
        Repository.questionPrograms = ["The hook /boats/lamp/.git/hooks/pre-commit", "The setting core.fsmonitor starts: ./look"]
        let dialog = open(trustMaker, { start: "4" })
        compare(part(dialog, "trustFolder").textFormat, Text.PlainText)
        compare(part(dialog, "trustPrograms").text, "The hook /boats/lamp/.git/hooks/pre-commit\n\nThe setting core.fsmonitor starts: ./look")
        keyClick(Qt.Key_Return)
        tryVerify(() => !dialog.visible)
        compare(Repository.calls, ["answer 4 false"], "Enter is Cancel here")
        dialog = open(trustMaker, { start: "4" })
        keyClick(Qt.Key_Escape)
        tryVerify(() => !dialog.visible)
        dialog = open(trustMaker, { start: "4" })
        press(dialog, "trustTrust")
        tryVerify(() => !dialog.visible)
        compare(Repository.calls, ["answer 4 false", "answer 4 false", "answer 4 true"])
    }
    function test_a_yes_is_for_the_folder_that_was_read() {
        Repository.question = 1
        Repository.questionFolder = "/boats/lamp"
        const dialog = open(trustMaker, { start: "1" })
        // Another repository is asked about while this is read.
        Repository.questionFolder = "/boats/bow"
        compare(part(dialog, "trustFolder").text, "/boats/lamp")
        Repository.question = 2
        Repository.shownChanged()
        tryVerify(() => !dialog.visible)
        compare(Repository.calls, ["answer 1 false"])
    }
}
