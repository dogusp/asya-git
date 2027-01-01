// The part of the window's frame that each system has of its own; one file for each. The title bar is ours on Linux and Windows. All of it is
// called on Qt's thread.
#pragma once

#include <QtCore/QString>

namespace asyaforgit {

// The window has its native one: the system's part is put on. Calling it again for the same window does nothing. What the system then tells
// goes to `buttonHeard` (Windows) and `roomMeasured` (macOS) in Rust.
void dressFrame();

// Where our maximise button is, in the window's own pixels; an empty one for none (Windows 11, whose snap layouts open over it).
void placeMaximise(int left, int top, int width, int height);

// Opens the menu that the system has for a window, at a point of it. False where there is none.
bool showWindowMenu(int left, int top);

// A double click on the title bar, where the user chose in the system what it does (macOS). False: we decide.
bool doubleClickTitle();

// Whether the window can be see-through, so that its corners can be round.
bool frameBlends();

// Whether the system rounds the corners itself.
bool frameRounds();

// How much higher Qt makes the window than it was told when it makes it, upwards; 0 for nothing. On macOS it is the title bar: Qt takes what it
// is told for the content below it, and for ever after it says the whole window.
int frameAddsAbove();

// A message of the system's own, without Qt's application. It returns when it was closed; false where the system has none.
bool tellNatively(const QString& title, const QString& text);

} // namespace asyaforgit
