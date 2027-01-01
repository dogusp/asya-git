// Drawing a line of code: plain text of which parts have colours and grounds. QML has coloured parts only in rich text, which text from a
// repository never is.
#pragma once

#include <QtCore/QString>
#include <QtCore/QVariant>
#include <QtGui/QPainter>

namespace asyaforgit {

// `runs` are numbers, three for each part: where it begins, how long it is, and its place in `palette` (see bridge/code_line.rs).
// A ground that is see-through is drawn as a line under the part instead: one for what changed, a dashed one for what was found.
// `offset` is how far the line is moved to the left; a line that wraps is not moved. From `from` to `to` it is selected.
void paintCode(QPainter& painter, const QString& text, const QVariant& runs, const QString& palette, const QString& family, int pixels,
    double lineHeight, double room, bool wraps, double offset, int from, int to);

// How high it is in this room.
double codeHeight(const QString& text, const QString& family, int pixels, double lineHeight, double room, bool wraps);

// The place in the text that is nearest to a point.
int codePosition(const QString& text, const QString& family, int pixels, double lineHeight, double room, bool wraps, double x, double y);

} // namespace asyaforgit
