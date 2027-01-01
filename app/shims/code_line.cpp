#include "asya-for-git/shims/code_line.h"

#include <algorithm>

#include <QtCore/QList>
#include <QtGui/QColor>
#include <QtGui/QFont>
#include <QtGui/QTextCharFormat>
#include <QtGui/QTextLayout>
#include <QtGui/QTextOption>

namespace asyaforgit {

namespace {

// The places in the palette, as in bridge/code_line.rs: first inks, then grounds, then a pair for what is selected.
constexpr qsizetype FIRST_GROUND = 8;
constexpr qsizetype FOUND_HERE_INK = 7;
constexpr qsizetype FOUND_HERE_GROUND = 10;
constexpr qsizetype SELECTED_INK = 11;
constexpr qsizetype SELECTED_GROUND = 12;
constexpr qsizetype PLAIN_INK = 6;
constexpr qsizetype PALETTE = 13;

// Wider than any line that is shown, and well inside of what Qt counts with.
constexpr double NO_END = 1'000'000;

QFont fontOf(const QString& family, int pixels)
{
    QFont font(family);
    font.setPixelSize(std::max(1, pixels));
    font.setFixedPitch(true);
    // What is written is what is seen: "!=" stays two letters.
    font.setFeature("liga", 0);
    font.setFeature("calt", 0);
    return font;
}

void layOut(QTextLayout& layout, double lineHeight, double room, bool wraps)
{
    QTextOption option;
    option.setWrapMode(wraps ? QTextOption::WrapAtWordBoundaryOrAnywhere : QTextOption::NoWrap);
    // Code begins at the left, whatever its first letter is.
    option.setTextDirection(Qt::LeftToRight);
    layout.setTextOption(option);
    layout.setCacheEnabled(true);
    layout.beginLayout();
    double top = 0;
    for (QTextLine line = layout.createLine(); line.isValid(); line = layout.createLine()) {
        line.setLineWidth(wraps ? std::max(1.0, room) : NO_END);
        line.setPosition(QPointF(0, top + (lineHeight - line.height()) / 2));
        top += lineHeight;
    }
    layout.endLayout();
}

QList<int> numbersOf(const QVariant& runs)
{
    if (runs.metaType() == QMetaType::fromType<QList<int>>())
        return runs.value<QList<int>>();
    QList<int> numbers;
    for (const QVariant& number : runs.toList())
        numbers.append(number.toInt());
    return numbers;
}

} // namespace

void paintCode(QPainter& painter, const QString& text, const QVariant& runs, const QString& palette, const QString& family, int pixels,
    double lineHeight, double room, bool wraps, double offset, int from, int to)
{
    QList<QColor> colours;
    for (const QStringView name : QStringView(palette).split(u' ', Qt::SkipEmptyParts))
        colours.append(QColor::fromString(name));
    if (colours.size() != PALETTE || text.isEmpty())
        return;

    const int length = static_cast<int>(text.size());
    QList<QTextLayout::FormatRange> formats;
    const QList<int> numbers = numbersOf(runs);
    for (qsizetype at = 0; at + 2 < numbers.size(); at += 3) {
        const int kind = numbers[at + 2];
        if (numbers[at] < 0 || numbers[at + 1] <= 0 || numbers[at] > length - numbers[at + 1] || kind < 0 || kind > FOUND_HERE_GROUND)
            continue;
        QTextLayout::FormatRange range;
        range.start = numbers[at];
        range.length = numbers[at + 1];
        if (kind < FIRST_GROUND)
            range.format.setForeground(colours[kind]);
        else if (colours[kind].alpha() > 0)
            range.format.setBackground(colours[kind]);
        else
            range.format.setUnderlineStyle(kind == FIRST_GROUND ? QTextCharFormat::SingleUnderline : QTextCharFormat::DashUnderline);
        if (kind == FOUND_HERE_GROUND)
            range.format.setForeground(colours[FOUND_HERE_INK]);
        formats.append(range);
    }

    QTextLayout layout(text, fontOf(family, pixels));
    layout.setFormats(formats);
    layOut(layout, lineHeight, room, wraps);

    QList<QTextLayout::FormatRange> selected;
    if (from >= 0 && to > from) {
        QTextLayout::FormatRange range;
        range.start = std::min(from, length);
        range.length = std::min(to, length) - range.start;
        range.format.setForeground(colours[SELECTED_INK]);
        range.format.setBackground(colours[SELECTED_GROUND]);
        selected.append(range);
    }
    painter.setRenderHint(QPainter::TextAntialiasing);
    painter.setPen(colours[PLAIN_INK]);
    layout.draw(&painter, QPointF(wraps ? 0 : -offset, 0), selected);
}

double codeHeight(const QString& text, const QString& family, int pixels, double lineHeight, double room, bool wraps)
{
    if (!wraps || text.isEmpty())
        return lineHeight;
    QTextLayout layout(text, fontOf(family, pixels));
    layOut(layout, lineHeight, room, true);
    return std::max(1, layout.lineCount()) * lineHeight;
}

int codePosition(const QString& text, const QString& family, int pixels, double lineHeight, double room, bool wraps, double x, double y)
{
    QTextLayout layout(text, fontOf(family, pixels));
    layOut(layout, lineHeight, room, wraps);
    if (layout.lineCount() == 0)
        return 0;
    const int line = std::clamp(static_cast<int>(y / std::max(1.0, lineHeight)), 0, layout.lineCount() - 1);
    return layout.lineAt(line).xToCursor(x);
}

} // namespace asyaforgit
