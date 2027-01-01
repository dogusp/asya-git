//! `WindowFrame`: where the window stands, its own buttons, and how wide its panes are.

use core::pin::Pin;

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QMap, QMapPair_QString_QVariant, QString, QStringList, QVariant};

use super::values::texts;
use crate::{
    commands::{CommandId, State},
    desk::{self, News},
    window::{
        buttons::{self, Button, Heard},
        panes::{self, Pane},
        place::{self, Area},
    },
};

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        /// Text.
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qstringlist.h");
        /// Texts.
        type QStringList = cxx_qt_lib::QStringList;
        include!("cxx-qt-lib/qrect.h");
        /// A rectangle.
        type QRect = cxx_qt_lib::QRect;
    }

    extern "Rust" {
        #[cxx_name = "buttonHeard"]
        fn button_heard(what: i32);

        #[cxx_name = "roomMeasured"]
        fn room_measured(end: f64);
    }

    #[namespace = "asyaforgit"]
    unsafe extern "C++" {
        include!("asya-for-git/shims/desktop.h");
        include!("asya-for-git/shims/frame.h");

        #[cxx_name = "screenCount"]
        fn screen_count() -> i32;

        #[cxx_name = "screenRoom"]
        fn screen_room(number: i32) -> QRect;

        #[cxx_name = "dressFrame"]
        fn dress_frame();

        #[cxx_name = "placeMaximise"]
        fn place_maximise(left: i32, top: i32, width: i32, height: i32);

        #[cxx_name = "showWindowMenu"]
        fn show_window_menu(left: i32, top: i32) -> bool;

        #[cxx_name = "doubleClickTitle"]
        fn double_click_title() -> bool;

        #[cxx_name = "frameBlends"]
        fn frame_blends() -> bool;

        #[cxx_name = "frameAddsAbove"]
        fn frame_adds_above() -> i32;

        #[cxx_name = "frameRounds"]
        fn frame_rounds() -> bool;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_singleton]
        #[qproperty(i32, open_width, READ, CONSTANT)]
        #[qproperty(i32, open_height, READ, CONSTANT)]
        #[qproperty(bool, opens_maximised, READ, CONSTANT)]
        #[qproperty(bool, opens_full_screen, READ, CONSTANT)]
        #[qproperty(bool, blends, READ, CONSTANT)]
        #[qproperty(bool, rounded_by_system, READ, CONSTANT)]
        #[qproperty(QStringList, buttons_left, READ, NOTIFY = frame_changed)]
        #[qproperty(QStringList, buttons_right, READ, NOTIFY = frame_changed)]
        #[qproperty(bool, maximise_over, READ, NOTIFY = frame_changed)]
        #[qproperty(bool, maximise_down, READ, NOTIFY = frame_changed)]
        #[qproperty(i32, mac_room, READ, NOTIFY = frame_changed)]
        #[qproperty(i32, sidebar_width, READ, NOTIFY = frame_changed)]
        #[qproperty(i32, commit_files_width, READ, NOTIFY = frame_changed)]
        #[qproperty(i32, repository_width, READ, NOTIFY = frame_changed)]
        #[qproperty(i32, worktree_width, READ, NOTIFY = frame_changed)]
        #[qproperty(i32, branch_width, READ, NOTIFY = frame_changed)]
        #[qproperty(bool, worktrees_shown, READ, NOTIFY = frame_changed)]
        type WindowFrame = super::WindowFrameRust;

        /// Something of it is another than before.
        #[qsignal]
        fn frame_changed(self: Pin<&mut WindowFrame>);

        /// The system had the pointer when our maximise button was clicked (Windows 11).
        #[qsignal]
        fn maximise_clicked(self: Pin<&mut WindowFrame>);

        /// The window is shown: the system's part of its frame is put on.
        #[qinvokable]
        fn dress(self: &WindowFrame);

        /// Where the maximise button is in the window.
        #[qinvokable]
        fn place_maximise_button(self: &WindowFrame, left: i32, top: i32, width: i32, height: i32);

        /// Opens the system's menu for the window.
        #[qinvokable]
        fn show_menu(self: &WindowFrame, left: i32, top: i32);

        /// What a double click on the title bar does: "maximise", "minimise" or "menu"; "nothing" also when the system did it.
        #[qinvokable]
        fn double_click(self: &WindowFrame) -> QString;

        /// Where the window is now and whether it fills the screen, for the next start.
        #[qinvokable]
        fn remember(self: &WindowFrame, left: i32, top: i32, width: i32, height: i32, maximised: bool, full_screen: bool);

        /// Makes a pane so wide: "sidebar", "commitFiles", "repository", "worktree" or "branch".
        #[qinvokable]
        fn set_pane(self: &WindowFrame, name: &QString, width: i32);

        /// Whether the pane is there that the keys make wider and narrower.
        #[qinvokable]
        fn report_sidebar(self: Pin<&mut WindowFrame>, shown: bool);
    }

    impl cxx_qt::Threading for WindowFrame {}
    impl cxx_qt::Initialize for WindowFrame {}
}

/// Behind [`qobject::WindowFrame`].
#[allow(clippy::struct_excessive_bools, reason = "each is a property of the object")]
pub struct WindowFrameRust {
    open_width: i32,
    open_height: i32,
    opens_maximised: bool,
    opens_full_screen: bool,
    blends: bool,
    rounded_by_system: bool,
    is_sidebar_shown: bool,
    clicks: i32,
    buttons_left: QStringList,
    buttons_right: QStringList,
    maximise_over: bool,
    maximise_down: bool,
    /// Below zero as long as it was not measured.
    mac_room: i32,
    sidebar_width: i32,
    commit_files_width: i32,
    repository_width: i32,
    worktree_width: i32,
    branch_width: i32,
    worktrees_shown: bool,
}

fn button_heard(what: i32) {
    if let Some(what) = Heard::from_number(what) {
        buttons::heard(what);
    }
}

fn room_measured(end: f64) {
    buttons::measured(end);
}

/// Wayland tells no window where it is.
fn tells_corners() -> bool {
    super::start::platform() != "wayland"
}

fn screens() -> Vec<Area> {
    (0..qobject::screen_count())
        .map(qobject::screen_room)
        .map(|room| Area { left: room.x(), top: room.y(), width: room.width(), height: room.height() })
        .collect()
}

/// How the window opens, as Qt has to be told.
fn opening() -> place::Opening {
    let rooms = screens();
    let opening = place::opening(&desk::state().window, &rooms);
    let above = qobject::frame_adds_above();
    if above > 0 { opening.without_title(above, &rooms) } else { opening }
}

/// What the window gets before anything in it is complete: its corner, unless the desktop chooses it. On macOS the menu bar makes the native window while
/// the QML is still being completed, and Qt reckons its title bar into the corner only then.
pub(super) fn first_properties() -> QMap<QMapPair_QString_QVariant> {
    let mut properties = QMap::<QMapPair_QString_QVariant>::default();
    if let Some((left, top)) = opening().corner.filter(|_| tells_corners()) {
        properties.insert(QString::from("x"), QVariant::from(&left));
        properties.insert(QString::from("y"), QVariant::from(&top));
    }
    properties
}

impl Default for WindowFrameRust {
    fn default() -> Self {
        let state = desk::state();
        let opening = opening();
        let mut frame = Self {
            open_width: opening.width,
            open_height: opening.height,
            opens_maximised: state.window.maximised,
            opens_full_screen: state.window.full_screen,
            blends: qobject::frame_blends(),
            rounded_by_system: qobject::frame_rounds(),
            is_sidebar_shown: false,
            clicks: buttons::now().clicks,
            buttons_left: QStringList::default(),
            buttons_right: QStringList::default(),
            maximise_over: false,
            maximise_down: false,
            mac_room: -1,
            sidebar_width: 0,
            commit_files_width: 0,
            repository_width: 0,
            worktree_width: 0,
            branch_width: 0,
            worktrees_shown: true,
        };
        frame.look_again();
        frame
    }
}

impl WindowFrameRust {
    /// Takes over what can change. Whether the maximise button was clicked since.
    fn look_again(&mut self) -> bool {
        let buttons = buttons::now();
        let panes = &desk::state().panes;
        self.buttons_left = texts(buttons.layout.left.iter().copied().map(Button::name));
        self.buttons_right = texts(buttons.layout.right.iter().copied().map(Button::name));
        self.maximise_over = buttons.maximise.is_over;
        self.maximise_down = buttons.maximise.is_down;
        self.mac_room = buttons.mac_room.unwrap_or(-1);
        self.sidebar_width = Pane::Sidebar.width(panes);
        self.commit_files_width = Pane::CommitFiles.width(panes);
        self.repository_width = Pane::Repository.width(panes);
        self.worktree_width = Pane::Worktree.width(panes);
        self.branch_width = Pane::Branch.width(panes);
        self.worktrees_shown = desk::settings().appearance.worktrees_in_toolbar;
        std::mem::replace(&mut self.clicks, buttons.clicks) != buttons.clicks
    }
}

impl qobject::WindowFrame {
    fn dress(&self) {
        qobject::dress_frame();
    }

    fn place_maximise_button(&self, left: i32, top: i32, width: i32, height: i32) {
        qobject::place_maximise(left, top, width, height);
    }

    fn show_menu(&self, left: i32, top: i32) {
        if !qobject::show_window_menu(left, top) {
            tracing::debug!("this desktop has no menu for a window");
        }
    }

    fn double_click(&self) -> QString {
        QString::from(if qobject::double_click_title() { "nothing" } else { buttons::now().double_click.name() })
    }

    fn remember(&self, left: i32, top: i32, width: i32, height: i32, maximised: bool, full_screen: bool) {
        let seen = Area { left, top, width, height };
        desk::note_state(|state| place::note(&mut state.window, seen, tells_corners(), maximised, full_screen));
        desk::set_commands([(CommandId::FullScreen, State::on().marked(full_screen))]);
    }

    fn set_pane(&self, name: &QString, width: i32) {
        if let Some(pane) = Pane::named(&name.to_string()) {
            panes::set(pane, width);
        } else {
            tracing::error!(%name, "there is no such pane");
        }
    }

    fn report_sidebar(mut self: Pin<&mut Self>, shown: bool) {
        self.as_mut().rust_mut().is_sidebar_shown = shown;
        panes::tell_commands(shown);
    }
}

impl cxx_qt::Initialize for qobject::WindowFrame {
    fn initialize(self: Pin<&mut Self>) {
        desk::news().listen(self.qt_thread(), |object, news| {
            // A setting hides the worktrees.
            if matches!(news, News::Frame | News::Look) {
                object.show_again();
            }
        });
        // What changed between the first look and now, nobody told.
        self.show_again();
    }
}

impl qobject::WindowFrame {
    fn show_again(mut self: Pin<&mut Self>) {
        let is_clicked = self.as_mut().rust_mut().look_again();
        self.as_mut().frame_changed();
        panes::tell_commands(self.is_sidebar_shown);
        if is_clicked {
            self.maximise_clicked();
        }
    }
}
