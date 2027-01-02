// macOS: NSOpenPanel as a sheet of our window (https://developer.apple.com/documentation/appkit/nsopenpanel), which needs no loop of its own.
//
// Without automatic reference counting, as all C++ here.
#include "asya-for-git/shims/desktop.h"
#include "asya-for-git/shims/folders.h"

#import <AppKit/AppKit.h>

#include "asya-for-git/src/bridge/folder_picker.cxxqt.h"

#if __has_feature(objc_arc)
#error "this file releases what it makes itself"
#endif

namespace asyaforgit {

bool askForPath(int number, bool isProgram, const QString& title, const QString& start)
{
    QWindow* window = mainWindow();
    if (window == nullptr || window->handle() == nullptr)
        return false;
    NSWindow* native = reinterpret_cast<NSView*>(window->winId()).window;
    if (native == nil)
        return false;
    @autoreleasepool {
        // The panel lives as long as its sheet: AppKit keeps it.
        NSOpenPanel* panel = [NSOpenPanel openPanel];
        panel.canChooseFiles = isProgram ? YES : NO;
        panel.canChooseDirectories = isProgram ? NO : YES;
        panel.canCreateDirectories = isProgram ? NO : YES;
        if (isProgram) {
            // Programs are in folders like /usr, which the panel hides. A link stays what it is: where it leads changes with every update.
            panel.showsHiddenFiles = YES;
            panel.resolvesAliases = NO;
        }
        panel.allowsMultipleSelection = NO;
        // A sheet has no title, so the words stand over the files.
        panel.message = title.toNSString();
        if (!start.isEmpty())
            panel.directoryURL = [NSURL fileURLWithPath:start.toNSString() isDirectory:YES];
        [panel beginSheetModalForWindow:native
                      completionHandler:^(NSModalResponse response) {
                          NSURL* url = response == NSModalResponseOK ? panel.URLs.firstObject : nil;
                          pathAnswered(number, url == nil ? QString() : QString::fromNSString(url.path), false);
                      }];
    }
    return true;
}

} // namespace asyaforgit
