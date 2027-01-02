//! `Shell`: the few things that belong to no screen: the clipboard, what is dropped on the window, what a screen reader is to say, the end of the app,
//! and why it could not start.

use core::pin::Pin;
use std::sync::OnceLock;

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QString, QStringList};

use super::values::texts;
use crate::{
    arrivals,
    desk::{self, News},
    running,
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
    }

    #[namespace = "asyaforgit"]
    unsafe extern "C++" {
        include!("asya-for-git/shims/desktop.h");

        #[cxx_name = "copyText"]
        fn copy_text(text: &QString);

        #[cxx_name = "raiseMainWindow"]
        fn raise_main_window();
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_singleton]
        #[qproperty(QString, version, READ, CONSTANT)]
        #[qproperty(QString, problem, READ, CONSTANT)]
        #[qproperty(QStringList, running, READ, NOTIFY)]
        type Shell = super::ShellRust;

        /// Puts a text into the clipboard.
        #[qinvokable]
        fn copy(self: &Shell, text: &QString);

        /// How many folders and files of this computer hang over the window. `list` is their `text/uri-list`.
        #[qinvokable]
        fn count_dropped(self: &Shell, list: &QString) -> i32;

        /// Whether all that hangs there is on another computer, so that it can't be opened by dropping it.
        #[qinvokable]
        fn is_dropped_from_elsewhere(self: &Shell, list: &QString) -> bool;

        /// Opens them, and says what it did not open.
        #[qinvokable]
        fn open_dropped(self: &Shell, list: &QString);

        /// Whether the window may close now: nothing writes. `running` says what does.
        #[qinvokable]
        fn may_close(self: &Shell) -> bool;

        /// Asks all that writes to stop. It has stopped when `running` is empty.
        #[qinvokable]
        fn stop_running(self: &Shell);

        /// A screen reader is to say this.
        #[qsignal]
        fn said(self: Pin<&mut Shell>, text: &QString, urgent: bool);

        /// The window is to close and the app to end.
        #[qsignal]
        fn quit_asked(self: Pin<&mut Shell>);
    }

    impl cxx_qt::Threading for Shell {}
    impl cxx_qt::Initialize for Shell {}
}

static PROBLEM: OnceLock<String> = OnceLock::new();

/// Why the app could not start.
pub(crate) fn set_problem(text: String) {
    // There is one start, and so one reason.
    let _ = PROBLEM.set(text);
}

/// Behind [`qobject::Shell`].
pub struct ShellRust {
    version: QString,
    problem: QString,
    running: QStringList,
}

impl Default for ShellRust {
    fn default() -> Self {
        Self {
            version: QString::from(env!("CARGO_PKG_VERSION")),
            problem: PROBLEM.get().map(QString::from).unwrap_or_default(),
            running: words(),
        }
    }
}

fn words() -> QStringList {
    texts(running::words().iter().map(String::as_str))
}

/// Brings the window to the front, with the token that the desktop gave whoever asks for it. Qt has no other way to take one than this variable, which
/// it reads and removes at once. It is written through Rust, whose own readers, every start of a program among them, wait for that.
fn come_to_the_front(token: Option<String>) {
    if let Some(token) = token.filter(|_| super::start::platform() == "wayland") {
        // SAFETY: Qt's thread reads it next, and every reader in Rust is kept off by the lock of `std`. A C library that reads the environment on
        // another thread at this very moment is not; none that we use is known to do so after the start, and Qt leaves no other way.
        unsafe { std::env::set_var("XDG_ACTIVATION_TOKEN", token) };
    }
    qobject::raise_main_window();
}

impl qobject::Shell {
    fn may_close(&self) -> bool {
        running::words().is_empty()
    }

    fn stop_running(&self) {
        running::stop_all();
    }

    fn copy(&self, text: &QString) {
        qobject::copy_text(text);
    }

    fn count_dropped(&self, list: &QString) -> i32 {
        i32::try_from(arrivals::count_dropped(&list.to_string())).unwrap_or(i32::MAX)
    }

    fn is_dropped_from_elsewhere(&self, list: &QString) -> bool {
        arrivals::is_dropped_from_elsewhere(&list.to_string())
    }

    fn open_dropped(&self, list: &QString) {
        arrivals::open_dropped(&list.to_string());
    }
}

impl cxx_qt::Initialize for qobject::Shell {
    fn initialize(self: Pin<&mut Self>) {
        let thread = self.qt_thread();
        desk::news().listen(self.qt_thread(), |mut object, news| match news {
            News::Say(text, is_urgent) => object.said(&QString::from(&text), is_urgent),
            News::Front(token) => come_to_the_front(token),
            News::Running => object.as_mut().look_again(),
            News::Quit => {
                desk::take_quit();
                object.quit_asked();
            }
            _ => {}
        });
        self.look_again();
        if desk::take_quit() {
            // Asked for before this was here. QML hears it once it is there itself; if the window is gone already, nothing is left to close.
            let _ = thread.queue(qobject::Shell::quit_asked);
        }
    }
}

impl qobject::Shell {
    fn look_again(mut self: Pin<&mut Self>) {
        self.as_mut().rust_mut().running = words();
        self.running_changed();
    }
}
