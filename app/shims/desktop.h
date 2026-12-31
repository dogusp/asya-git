// What the window needs of the desktop and QML has no word for: the clipboard, coming to the front, the screens there are.
#pragma once

#include <QtCore/QRect>
#include <QtCore/QString>
#include <QtGui/QWindow>

namespace asyaforgit {

// The window with the objectName "mainWindow", or null.
QWindow* mainWindow();

void copyText(const QString& text);

// Brings the window to the front. On Wayland Qt takes the token for it from XDG_ACTIVATION_TOKEN, and takes that away.
void raiseMainWindow();

// How many screens there are, and the room for windows on each; the main screen is the first.
int screenCount();
QRect screenRoom(int number);

// Our icons are all in the program: none is looked for in the folders of the desktop's themes.
void useNoIconTheme();

} // namespace asyaforgit
