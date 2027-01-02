import QtQuick
import QtTest
import AsyaForGit

// The first start: signing in with all its states, name and email, and the page without a repository.
TestCase {
    id: testCase

    name: "Start"
    width: 1000
    height: 760
    visible: true
    when: windowShown

    property var wanted: []

    function init() {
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

        function onWanted(dialog, text) { testCase.wanted.push(dialog) }
    }
    Component { id: stepsMaker; SignInSteps { width: 480 } }
    Component { id: welcomeMaker; Welcome { width: testCase.width; height: testCase.height } }
    Component { id: startMaker; GettingStarted { width: testCase.width; height: testCase.height } }
    Component { id: dialogMaker; SignInDialog {} }
    Component { id: spyMaker; SignalSpy {} }

    function make(maker, properties) {
        const item = createTemporaryObject(maker, testCase, properties ?? {})
        verify(item)
        return item
    }
    function part(item, name) {
        const found = findChild(item, name)
        verify(found, name)
        return found
    }
    // Every field there is, in whatever step.
    function fields(item) {
        let found = item.echoMode !== undefined ? [item] : []
        for (const child of item.children)
            found = found.concat(fields(child))
        return found
    }

    // --- Signing in ---

    function test_every_service_opens_the_browser_and_asks_for_nothing() {
        const steps = make(stepsMaker)
        for (const name of ["signInGitHub", "signInGitLab", "signInBitbucket"])
            part(steps, name).click()
        compare(steps.session.calls, ["begin github", "begin gitlab", "begin bitbucket"])
        verify(fields(steps).every(field => !field.visible), "nothing can be typed")
    }
    function test_only_what_this_build_offers_can_be_chosen() {
        const before = Shell.offered
        Shell.offered = ["github"]
        const steps = make(stepsMaker)
        const shown = ["signInGitHub", "signInGitLab", "signInBitbucket", "ownGitHub", "ownGitLab", "ownBitbucket"].filter(name => part(steps, name).visible)
        Shell.offered = before
        compare(shown, ["signInGitHub", "ownGitHub"])
    }
    function test_a_code_is_copied_and_stands_beside_its_server() {
        const steps = make(stepsMaker)
        steps.session.server = "github.com"
        steps.session.code = "ABCD-1234"
        steps.session.step = "code"
        compare(Shell.copied, "", "nothing is copied before a click")
        compare([part(steps, "codeServer").text, part(steps, "code").text], ["github.com", "ABCD-1234"])
        compare(part(steps, "code").Accessible.name, "Code A B C D - 1 2 3 4")
        verify(!part(steps, "signInWaiting").visible)
        part(steps, "openBrowser").click()
        compare(Shell.copied, "ABCD-1234")
        verify(part(steps, "signInWaiting").visible)
        compare(part(steps, "openBrowser").text, "Open the browser again")
    }
    function test_a_code_can_be_copied_by_itself_and_marked() {
        const steps = make(stepsMaker)
        steps.session.code = "ABCD-1234"
        steps.session.step = "code"
        part(steps, "copyCode").click()
        compare([Shell.copied, steps.session.calls], ["ABCD-1234", []])
        compare(part(steps, "copyCode").text, "Copied")
        steps.session.code = "EFGH-5678"
        compare(part(steps, "copyCode").text, "Copy")
        const code = part(steps, "code")
        tryVerify(() => code.x + code.width <= part(steps, "copyCode").x, 5000, "they stand beside each other")
        mouseDoubleClickSequence(code, 5, code.height / 2)
        verify(code.selectedText.length > 0)
        keyClick(Qt.Key_X)
        compare(code.text, "EFGH-5678")
    }
    function test_waiting_can_be_stopped_and_has_another_way() {
        const steps = make(stepsMaker)
        steps.session.address = "https://git.example/authorize"
        steps.session.step = "waiting"
        part(steps, "copyAddress").click()
        compare(Shell.copied, "https://git.example/authorize")
        part(steps, "browserAgain").click()
        part(steps, "signInStop").click()
        compare(steps.session.calls, ["browser", "back"])
        verify(part(steps, "signInGitHub").visible)
    }
    function test_an_own_server_needs_its_application_and_only_one_kind_a_secret() {
        const steps = make(stepsMaker)
        part(steps, "ownGitLab").click()
        verify(!part(steps, "ownSecret").visible)
        part(steps, "ownAddress").text = "https://git.example"
        verify(part(steps, "ownCallback").visible)
        part(steps, "ownId").text = "an-id"
        part(steps, "ownSend").click()
        compare(steps.session.calls[0].trim(), "own https://git.example an-id")
        steps.session.showForm("bitbucket-data-center")
        verify(part(steps, "ownSecret").visible)
        compare(part(steps, "ownSecret").input.echoMode, TextInput.Password)
    }
    function test_the_form_says_what_the_administrator_has_to_know() {
        const steps = make(stepsMaker)
        const text = (kind) => {
            steps.session.showForm(kind)
            return part(steps, "ownToldAdministrator").text
        }
        verify(text("github").includes("device flow"))
        verify(text("gitlab").includes("write_repository") && !text("gitlab").includes("90 days"))
        const own = text("bitbucket-data-center")
        verify(own.includes("90 days") && own.includes("http,") && own.includes("administer projects"))
    }
    function test_back_forgets_the_secret() {
        const steps = make(stepsMaker)
        steps.session.showForm("bitbucket-data-center")
        part(steps, "ownSecret").text = "made-up"
        part(steps, "ownBack").click()
        compare(part(steps, "ownSecret").text, "")
    }
    function test_a_failure_says_why_and_is_tried_again() {
        const steps = make(stepsMaker)
        steps.session.problem = "The sign-in took too long."
        steps.session.step = "failed"
        compare(part(steps, "signInProblem").text, "The sign-in took too long.")
        part(steps, "signInRetry").click()
        compare(steps.session.calls, ["retry"])
    }
    function test_a_sign_in_that_lasts_until_the_end_is_told() {
        const steps = make(stepsMaker)
        const spy = make(spyMaker, { target: steps, signalName: "finished" })
        steps.session.step = "done"
        verify(!part(steps, "untilExit").visible)
        steps.session.untilExit = true
        verify(part(steps, "untilExit").visible)
        part(steps, "signInGoOn").click()
        compare(spy.count, 1)
    }
    function test_the_keyboard_goes_along_with_the_steps() {
        const steps = make(stepsMaker)
        steps.takeKeyboard()
        verify(part(steps, "signInGitHub").activeFocus)
        steps.session.step = "waiting"
        tryVerify(() => part(steps, "signInStop").activeFocus)
        steps.session.step = "failed"
        tryVerify(() => part(steps, "signInRetry").activeFocus)
    }
    function test_signing_in_again_begins_at_once() {
        const dialog = make(dialogMaker, { start: "github git.example 7" })
        dialog.show(false)
        tryVerify(() => dialog.opened)
        compare(part(dialog.contentItem, "signInSteps").session.calls, ["again github git.example 7"])
    }

    // --- The welcome ---

    function test_the_welcome_goes_on_without_an_account() {
        const welcome = make(welcomeMaker)
        part(welcome, "withoutSignIn").click()
        verify(part(welcome, "commitName").visible && !part(welcome, "signInSteps").visible)
        compare([part(welcome, "commitName").text, part(welcome, "commitEmail").text], ["Mara Lind", "mara@example.org"])
        part(welcome, "identitySave").click()
        compare(Repository.calls, ["end welcome"])
    }
    function test_a_late_answer_takes_nothing_away_that_was_typed() {
        const welcome = make(welcomeMaker)
        part(welcome, "withoutSignIn").click()
        const name = part(welcome, "commitName")
        name.text = "Mara L."
        name.edited()
        welcome.fill()
        compare([name.text, part(welcome, "commitEmail").text], ["Mara L.", "mara@example.org"])
    }
    function test_name_and_email_can_wait() {
        const welcome = make(welcomeMaker)
        part(welcome, "withoutSignIn").click()
        part(welcome, "identityLater").click()
        compare(Repository.calls, ["end welcome"])
    }

    // --- No repository ---

    function test_the_first_page_leads_to_each_way() {
        Repository.page = "begin"
        const page = make(startMaker)
        verify(!part(page, "startChoose").visible)
        for (const name of ["startClone", "startCreate", "startAdd"])
            part(page, name).click()
        compare(Commands.ran, ["clone-repository", "new-repository", "add-repository"])
        part(page, "startSignIn").click()
        compare(wanted, ["sign-in"])
        Accounts.signIn("mara", "git.example")
        verify(!part(page, "startSignIn").visible)
    }
    function test_with_repositories_it_leads_to_the_list() {
        Repository.page = "choose"
        const page = make(startMaker)
        compare(part(page, "pageTitle").text, "No repository is open")
        part(page, "startChoose").click()
        compare(Commands.ran, ["repositories"])
        Repository.coming = "lamp"
        compare(part(page, "pageTitle").text, "Opening lamp…")
    }
}
