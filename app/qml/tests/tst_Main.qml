import QtQuick
import QtTest
import AsyaForGit

// The window itself: where it opens, what it remembers, its line and corners.
TestCase {
    id: testCase

    name: "Main"
    width: 200
    height: 100
    visible: true
    when: windowShown

    function cleanup() {
        Session.reset()
        WindowFrame.reset()
        WindowFrame.placed = false
        WindowFrame.opensMaximised = false
        WindowFrame.opensFullScreen = false
        WindowFrame.blends = true
        Commands.reset()
        Repository.reset()
        Shell.reset()
    }

    Component { id: mainMaker; Main {} }

    function make() {
        const window = createTemporaryObject(mainMaker, null)
        verify(window)
        tryVerify(() => window.visible)
        return window
    }

    function test_it_opens_where_it_was() {
        WindowFrame.placed = true
        WindowFrame.openLeft = 30
        WindowFrame.openTop = 40
        const window = make()
        compare([window.x, window.y, window.width, window.height], [30, 40, 1280, 800])
        verify(WindowFrame.calls.includes("dress"))
        tryVerify(() => WindowFrame.calls.includes("remember 1280 800 false false"))
    }
    function test_it_opens_as_large_as_it_was() {
        WindowFrame.opensMaximised = true
        const window = make()
        tryCompare(window, "visibility", Window.Maximized)
        verify(!window.framed && window.corner === 0)
    }
    function test_its_corners_are_round_where_they_can_be() {
        const window = make()
        compare([window.framed, window.corner], [true, Theme.radiusFloating])
        WindowFrame.blends = false
        compare([window.framed, window.corner], [true, 0])
        Session.system = "macos"
        verify(!window.framed)
    }
    function test_full_screen_and_back() {
        const window = make()
        Commands.asked("full-screen")
        tryCompare(window, "visibility", Window.FullScreen)
        Commands.asked("full-screen")
        tryCompare(window, "visibility", Window.Windowed)
        window.showMaximized()
        tryCompare(window, "visibility", Window.Maximized)
        Commands.asked("full-screen")
        tryCompare(window, "visibility", Window.FullScreen)
        Commands.asked("full-screen")
        tryCompare(window, "visibility", Window.Maximized)
    }
    function test_windows_hears_where_the_maximise_button_is() {
        Session.system = "windows"
        const window = make()
        // The second of three buttons of 46, from the right.
        tryVerify(() => WindowFrame.calls.includes("place " + (1280 - 2 * 46) + " 0 46 43"))
        WindowFrame.maximiseClicked()
        tryCompare(window, "visibility", Window.Maximized)
    }
    function test_it_does_not_close_over_what_writes() {
        const window = make()
        Shell.running = ["Pushing"]
        window.close()
        verify(window.visible)
        Shell.running = []
        tryVerify(() => !window.visible)
    }
    function test_closing_remembers() {
        const window = make()
        window.width = 1100
        window.close()
        verify(WindowFrame.calls.includes("remember 1100 800 false false"))
        verify(!window.visible)
    }
    function test_the_page_follows_what_is_open() {
        const window = make()
        verify(findChild(window.contentItem, "toolbar").visible)
        Repository.page = "welcome"
        verify(findChild(window.contentItem, "signInSteps") && !findChild(window.contentItem, "toolbar").visible)
        Repository.page = "begin"
        verify(findChild(window.contentItem, "startClone") && findChild(window.contentItem, "toolbar").visible)
        Repository.page = "repository"
        verify(!findChild(window.contentItem, "startClone"))
    }
    function test_what_rust_wants_opens() {
        const window = make()
        const place = findChild(window.contentItem, "windowBody").dialogPlace
        Repository.question = 1
        for (const dialog of ["add-repository", "clone-repository", "locate-repository", "new-repository", "publish-repository", "remove-repository", "rename-repository", "sign-in",
                              "sign-in-again", "trust-repository"]) {
            Repository.want(dialog, "1")
            tryVerify(() => place.current?.opened ?? false, 5000, dialog)
            compare(place.current.start, "1", dialog)
            place.current.close()
            tryVerify(() => !place.current, 5000, dialog)
        }
    }
}
