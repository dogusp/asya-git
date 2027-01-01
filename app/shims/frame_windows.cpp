// Windows: snapping, and the snap layouts of Windows 11 over our maximise button. Windows finds that button by asking the window what lies
// under the pointer, and the answer has to be HTMAXBUTTON
// (https://learn.microsoft.com/windows/apps/desktop/modernize/ui/apply-snap-layout-menu). From then on it sends the messages of a frame for
// the button and none that Qt makes a hover or a click of, so those go to Rust, which decides how it looks and when it was clicked.
//
// Snapping needs the styles of a window with a frame, which Qt does not give one without. Qt answers WM_NCCALCSIZE for such a window with no
// frame at all, so they draw nothing.
#include "asya-for-git/shims/desktop.h"
#include "asya-for-git/shims/frame.h"

#include <QtCore/QAbstractNativeEventFilter>
#include <QtCore/QCoreApplication>
#include <QtCore/QOperatingSystemVersion>
#include <QtCore/QPointer>
#include <QtCore/QRect>

#include <qt_windows.h>

#include <dwmapi.h>
#include <windowsx.h>

#include "asya-for-git/src/bridge/frame.cxxqt.h"

namespace asyaforgit {

namespace {

constexpr LONG_PTR SNAPPING = WS_THICKFRAME | WS_MAXIMIZEBOX | WS_MINIMIZEBOX | WS_SYSMENU;
// By number: older SDKs do not name it.
constexpr DWORD CORNERS = 33; // DWMWA_WINDOW_CORNER_PREFERENCE
constexpr DWORD ROUND = 2; // DWMWCP_ROUND

// As `Heard::from_number` in src/window/buttons.rs has them.
enum Heard : int { Over = 0, Away = 1, Press = 2, Release = 3 };

QRect& maximise()
{
    static QRect place;
    return place;
}

bool isWindows11()
{
    return QOperatingSystemVersion::current() >= QOperatingSystemVersion::Windows11;
}

// Watches the messages of one window, and goes with it.
class Frame final : public QObject, public QAbstractNativeEventFilter {
public:
    explicit Frame(QWindow* window)
        : QObject(window)
        , m_window(window)
        , m_native(reinterpret_cast<HWND>(window->winId()))
    {
        QCoreApplication::instance()->installNativeEventFilter(this);
        if (isWindows11())
            DwmSetWindowAttribute(m_native, CORNERS, &ROUND, sizeof(ROUND));
        // The styles are added as the change is announced, below: now, and whenever Qt sets its own.
        SetWindowLongPtrW(m_native, GWL_STYLE, GetWindowLongPtrW(m_native, GWL_STYLE));
        SetWindowPos(m_native, nullptr, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }

    HWND native() const { return m_native; }

    // A posted message comes here without a `result`, a sent one with it.
    bool nativeEventFilter(const QByteArray&, void* data, qintptr* result) override
    {
        const MSG& message = *static_cast<const MSG*>(data);
        if (message.hwnd != m_native)
            return false;
        const bool onButton = message.wParam == HTMAXBUTTON;
        switch (message.message) {
        case WM_STYLECHANGING:
            if (static_cast<int>(message.wParam) == GWL_STYLE)
                reinterpret_cast<STYLESTRUCT*>(message.lParam)->styleNew |= DWORD(SNAPPING);
            return false;
        case WM_NCHITTEST:
            if (result == nullptr || !isOverMaximise(message.lParam))
                return false;
            *result = HTMAXBUTTON;
            return true;
        case WM_NCMOUSEMOVE:
            buttonHeard(onButton ? Over : Away);
            if (onButton)
                hearWhenItLeaves();
            return false;
        case WM_NCMOUSELEAVE:
            m_isTracked = false;
            buttonHeard(Away);
            return false;
        // Not passed on: Windows would hold the pointer and draw a button of its own.
        case WM_NCLBUTTONDOWN:
        case WM_NCLBUTTONDBLCLK:
            if (onButton)
                buttonHeard(Press);
            return onButton;
        case WM_NCLBUTTONUP:
            if (onButton)
                buttonHeard(Release);
            return onButton;
        default:
            return false;
        }
    }

private:
    bool isOverMaximise(LPARAM place) const
    {
        POINT point{GET_X_LPARAM(place), GET_Y_LPARAM(place)};
        if (!isWindows11() || maximise().isEmpty() || !ScreenToClient(m_native, &point))
            return false;
        const qreal scale = m_window->devicePixelRatio();
        return QRectF(maximise()).contains(QPointF(point.x / scale, point.y / scale));
    }

    // Windows says once that the pointer left, when it was asked to.
    void hearWhenItLeaves()
    {
        if (m_isTracked)
            return;
        TRACKMOUSEEVENT question{};
        question.cbSize = sizeof(question);
        question.dwFlags = TME_LEAVE | TME_NONCLIENT;
        question.hwndTrack = m_native;
        m_isTracked = TrackMouseEvent(&question) != FALSE;
    }

    QWindow* m_window;
    HWND m_native;
    bool m_isTracked = false;
};

QPointer<Frame>& frame()
{
    static QPointer<Frame> one;
    return one;
}

} // namespace

void dressFrame()
{
    QWindow* window = mainWindow();
    if (window == nullptr || window->handle() == nullptr)
        return;
    // Qt makes another native window when the flags change.
    if (frame() && frame()->native() == reinterpret_cast<HWND>(window->winId()))
        return;
    delete frame();
    frame() = new Frame(window);
}

void placeMaximise(int left, int top, int width, int height)
{
    maximise() = QRect(left, top, width, height);
}

bool showWindowMenu(int left, int top)
{
    QWindow* window = mainWindow();
    if (window == nullptr || window->handle() == nullptr)
        return false;
    const auto native = reinterpret_cast<HWND>(window->winId());
    HMENU menu = GetSystemMenu(native, FALSE);
    if (menu == nullptr)
        return false;
    const bool isLarge = IsZoomed(native) != FALSE;
    const auto offer = [menu](UINT entry, bool isOn) { EnableMenuItem(menu, entry, MF_BYCOMMAND | (isOn ? MF_ENABLED : MF_GRAYED)); };
    offer(SC_RESTORE, isLarge);
    offer(SC_MOVE, !isLarge);
    offer(SC_SIZE, !isLarge);
    offer(SC_MAXIMIZE, !isLarge);
    SetMenuDefaultItem(menu, SC_CLOSE, FALSE);
    const qreal scale = window->devicePixelRatio();
    POINT point{qRound(left * scale), qRound(top * scale)};
    ClientToScreen(native, &point);
    const BOOL chosen = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, point.x, point.y, 0, native, nullptr);
    if (chosen != 0)
        PostMessageW(native, WM_SYSCOMMAND, static_cast<WPARAM>(chosen), 0);
    return true;
}

bool doubleClickTitle()
{
    return false;
}

bool frameBlends()
{
    return false;
}

int frameAddsAbove()
{
    return 0;
}

bool frameRounds()
{
    return isWindows11();
}

bool tellNatively(const QString& title, const QString& text)
{
    return MessageBoxW(nullptr, reinterpret_cast<LPCWSTR>(text.utf16()), reinterpret_cast<LPCWSTR>(title.utf16()),
                       MB_OK | MB_ICONERROR | MB_SETFOREGROUND) != 0;
}

} // namespace asyaforgit
