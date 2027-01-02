// The system's own dialog for choosing a folder or a program; one file for each system. On Linux Rust asks the portal of the desktop instead.
#pragma once

#include <QtCore/QString>

namespace asyaforgit {

// Opens it over our window, at the folder `start`, and returns at once. Called on Qt's thread. The answer goes to `pathAnswered` in Rust with the
// same number, from any thread: the path, or an empty text for none, and whether the dialog could not be opened. False where there is none.
bool askForPath(int number, bool isProgram, const QString& title, const QString& start);

} // namespace asyaforgit
