// macOS: the window is an ordinary one whose title bar is see-through and lies over our content; Qt makes it so for the flags in Main.qml.
// AppKit does full screen, tiling, shadow and corners. Its three buttons are never moved by hand, which AppKit undoes: an empty toolbar in
// the compact style makes the title bar higher, and how much room the buttons take is measured.
//
// Without automatic reference counting, as all C++ here.
#include "asya-for-git/shims/desktop.h"
#include "asya-for-git/shims/frame.h"

#import <AppKit/AppKit.h>

#include "asya-for-git/src/bridge/frame.cxxqt.h"

#if __has_feature(objc_arc)
#error "this file releases what it makes itself"
#endif

namespace asyaforgit {

namespace {

NSWindow* native()
{
    QWindow* window = mainWindow();
    return window == nullptr || window->handle() == nullptr ? nil : reinterpret_cast<NSView*>(window->winId()).window;
}

void measure(NSWindow* window)
{
    [window layoutIfNeeded];
    NSButton* last = [window standardWindowButton:NSWindowZoomButton];
    const NSRect place = last == nil ? NSZeroRect : [last convertRect:last.bounds toView:nil];
    roomMeasured(NSMaxX(place));
}

void putToolbarOn(NSWindow* window)
{
    const NSRect size = window.frame;
    NSToolbar* toolbar = [[NSToolbar alloc] initWithIdentifier:@"AsyaForGitTitleBar"];
    toolbar.allowsUserCustomization = NO;
    window.toolbar = toolbar;
    [toolbar release];
    // AppKit may make the window higher by the toolbar: its size is the user's.
    if (!NSEqualRects(size, window.frame))
        [window setFrame:size display:YES];
    measure(window);
}

void hear(NSNotificationName name, NSWindow* window, void (^what)(NSWindow*))
{
    [NSNotificationCenter.defaultCenter addObserverForName:name
                                                    object:window
                                                     queue:nil
                                                usingBlock:^(NSNotification* told) {
                                                    what(static_cast<NSWindow*>(told.object));
                                                }];
}

} // namespace

void dressFrame()
{
    @autoreleasepool {
        static NSWindow* dressed = nil;
        NSWindow* window = native();
        if (window == nil || window == dressed)
            return;
        dressed = window;
        // Our bar says the name; the system keeps it for Mission Control, the Dock and VoiceOver.
        window.titleVisibility = NSWindowTitleHidden;
        window.toolbarStyle = NSWindowToolbarStyleUnifiedCompact;
        window.titlebarSeparatorStyle = NSTitlebarSeparatorStyleNone;
        if (!(window.styleMask & NSWindowStyleMaskFullScreen))
            putToolbarOn(window);
        else
            roomMeasured(-1);
        // In full screen AppKit would show the toolbar over the content, and there are no buttons.
        hear(NSWindowWillEnterFullScreenNotification, window, ^(NSWindow* told) {
            told.toolbar = nil;
            roomMeasured(-1);
        });
        hear(NSWindowDidExitFullScreenNotification, window, ^(NSWindow* told) {
            putToolbarOn(told);
        });
    }
}

void placeMaximise(int, int, int, int)
{
}

bool showWindowMenu(int, int)
{
    return false;
}

// What the user chose in System Settings, Desktop & Dock.
bool doubleClickTitle()
{
    @autoreleasepool {
        NSWindow* window = native();
        if (window == nil)
            return false;
        if (window.styleMask & NSWindowStyleMaskFullScreen)
            return true;
        NSString* action = [NSUserDefaults.standardUserDefaults stringForKey:@"AppleActionOnDoubleClick"];
        if ([action isEqualToString:@"None"])
            return true;
        if ([action isEqualToString:@"Minimize"])
            [window performMiniaturize:nil];
        else
            [window performZoom:nil];
        return true;
    }
}

bool frameBlends()
{
    return false;
}

// As `QCocoaWindow::initialize` reckons it, with the window's style before its content goes below the title bar.
int frameAddsAbove()
{
    const NSRect content = NSMakeRect(0, 0, 100, 100);
    const NSWindowStyleMask style = NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskMiniaturizable | NSWindowStyleMaskResizable;
    const NSRect whole = [NSWindow frameRectForContentRect:content styleMask:style];
    return static_cast<int>(whole.size.height - content.size.height);
}

bool frameRounds()
{
    return true;
}

// CoreFoundation's, which needs no running application.
bool tellNatively(const QString& title, const QString& text)
{
    CFStringRef header = title.toCFString();
    CFStringRef message = text.toCFString();
    CFOptionFlags answer = 0;
    const SInt32 error = CFUserNotificationDisplayAlert(0, kCFUserNotificationStopAlertLevel, nullptr, nullptr, nullptr, header, message,
                                                        nullptr, nullptr, nullptr, &answer);
    CFRelease(header);
    CFRelease(message);
    return error == 0;
}

} // namespace asyaforgit
