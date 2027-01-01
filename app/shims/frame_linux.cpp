// Linux: the compositor's own menu for the window, which Qt does not reach. Wayland has a request for it in xdg-shell, X11 a message that
// window managers know. Moving and resizing go through Qt.
#include "asya-for-git/shims/desktop.h"
#include "asya-for-git/shims/frame.h"

#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <memory>

#include <QtGui/QGuiApplication>
#include <QtGui/qguiapplication_platform.h>
#include <qpa/qplatformnativeinterface.h>

#include <wayland-client-core.h>
#include <xcb/xcb.h>

namespace asyaforgit {

namespace {

// `show_window_menu` is the fifth request of xdg_toplevel, there since its first version
// (https://wayland.app/protocols/xdg-shell#xdg_toplevel:request:show_window_menu).
constexpr std::uint32_t SHOW_WINDOW_MENU = 4;

bool showOnWayland(QWindow* window, int left, int top)
{
    auto* wayland = qGuiApp->nativeInterface<QNativeInterface::QWaylandApplication>();
    auto* native = QGuiApplication::platformNativeInterface();
    if (wayland == nullptr || native == nullptr)
        return false;
    auto* toplevel = static_cast<wl_proxy*>(native->nativeResourceForWindow("xdg_toplevel", window));
    wl_seat* seat = wayland->lastInputSeat();
    if (toplevel == nullptr || seat == nullptr)
        return false;
    wl_proxy_marshal_flags(toplevel, SHOW_WINDOW_MENU, nullptr, wl_proxy_get_version(toplevel), 0, seat, wayland->lastInputSerial(), left, top);
    return true;
}

struct Freed {
    void operator()(void* memory) const { std::free(memory); }
};

xcb_atom_t atom(xcb_connection_t* connection, const char* name)
{
    const auto question = xcb_intern_atom(connection, 0, static_cast<std::uint16_t>(std::strlen(name)), name);
    const std::unique_ptr<xcb_intern_atom_reply_t, Freed> answer(xcb_intern_atom_reply(connection, question, nullptr));
    return answer ? answer->atom : static_cast<xcb_atom_t>(XCB_ATOM_NONE);
}

xcb_connection_t* x11()
{
    auto* application = qGuiApp->nativeInterface<QNativeInterface::QX11Application>();
    return application == nullptr ? nullptr : application->connection();
}

bool showOnX11(QWindow* window, int left, int top)
{
    xcb_connection_t* connection = x11();
    if (connection == nullptr)
        return false;
    const xcb_window_t root = xcb_setup_roots_iterator(xcb_get_setup(connection)).data->root;
    const auto id = static_cast<xcb_window_t>(window->winId());
    // The menu wants the pointer, which the press on our window holds.
    xcb_ungrab_pointer(connection, XCB_CURRENT_TIME);
    const auto question = xcb_translate_coordinates(connection, id, root, static_cast<std::int16_t>(left * window->devicePixelRatio()),
                                                    static_cast<std::int16_t>(top * window->devicePixelRatio()));
    const std::unique_ptr<xcb_translate_coordinates_reply_t, Freed> place(xcb_translate_coordinates_reply(connection, question, nullptr));
    if (!place)
        return false;
    xcb_client_message_event_t message{};
    message.response_type = XCB_CLIENT_MESSAGE;
    message.format = 32;
    message.window = id;
    message.type = atom(connection, "_GTK_SHOW_WINDOW_MENU");
    message.data.data32[1] = static_cast<std::uint32_t>(place->dst_x);
    message.data.data32[2] = static_cast<std::uint32_t>(place->dst_y);
    xcb_send_event(connection, 0, root, XCB_EVENT_MASK_SUBSTRUCTURE_REDIRECT | XCB_EVENT_MASK_SUBSTRUCTURE_NOTIFY,
                   reinterpret_cast<const char*>(&message));
    xcb_flush(connection);
    return true;
}

} // namespace

void dressFrame()
{
}

void placeMaximise(int, int, int, int)
{
}

bool showWindowMenu(int left, int top)
{
    QWindow* window = mainWindow();
    if (window == nullptr || window->handle() == nullptr)
        return false;
    const QString platform = QGuiApplication::platformName();
    if (platform == QLatin1String("wayland"))
        return showOnWayland(window, left, top);
    return platform == QLatin1String("xcb") && showOnX11(window, left, top);
}

bool doubleClickTitle()
{
    return false;
}

bool frameBlends()
{
    if (QGuiApplication::platformName() != QLatin1String("xcb"))
        return true;
    // On X11 a compositing manager owns this name; without one what is see-through is black.
    xcb_connection_t* connection = x11();
    if (connection == nullptr)
        return false;
    const auto question = xcb_get_selection_owner(connection, atom(connection, "_NET_WM_CM_S0"));
    const std::unique_ptr<xcb_get_selection_owner_reply_t, Freed> answer(xcb_get_selection_owner_reply(connection, question, nullptr));
    return answer && answer->owner != XCB_WINDOW_NONE;
}

int frameAddsAbove()
{
    return 0;
}

bool frameRounds()
{
    return false;
}

bool tellNatively(const QString&, const QString&)
{
    return false;
}

} // namespace asyaforgit
