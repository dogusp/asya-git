#include "asya-for-git/shims/desktop.h"

#include <QtCore/QStringList>
#include <QtGui/QClipboard>
#include <QtGui/QGuiApplication>
#include <QtGui/QIcon>
#include <QtGui/QScreen>

namespace asyaforgit {

QWindow* mainWindow()
{
    const auto windows = QGuiApplication::topLevelWindows();
    for (QWindow* window : windows) {
        if (window->objectName() == QLatin1String("mainWindow"))
            return window;
    }
    return nullptr;
}

void copyText(const QString& text)
{
    if (QClipboard* clipboard = QGuiApplication::clipboard())
        clipboard->setText(text);
}

void raiseMainWindow()
{
    QWindow* window = mainWindow();
    if (window == nullptr)
        return;
    window->setWindowStates(window->windowStates() & ~Qt::WindowMinimized);
    window->raise();
    window->requestActivate();
}

int screenCount()
{
    return static_cast<int>(QGuiApplication::screens().size());
}

QRect screenRoom(int number)
{
    const auto screens = QGuiApplication::screens();
    return number >= 0 && number < screens.size() ? screens.at(number)->availableGeometry() : QRect();
}

void useNoIconTheme()
{
    // An empty list would mean the system's folders.
    const QStringList nowhere{QStringLiteral(":/asya-for-git/no-icon-theme")};
    QIcon::setThemeSearchPaths(nowhere);
    QIcon::setFallbackSearchPaths(nowhere);
}

} // namespace asyaforgit
