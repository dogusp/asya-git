//! Qt's application and its engine, which load only what is ours (`shims/start.cpp`).

use std::{
    ffi::OsStr,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use cxx_qt_lib::{QByteArray, QGuiApplication, QQmlApplicationEngine, QString, QUrl};

pub(crate) use super::shell::set_problem;
use crate::{arrivals, ending};

#[cxx_qt::bridge]
pub mod ffi {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        /// Text.
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qbytearray.h");
        /// Bytes.
        type QByteArray = cxx_qt_lib::QByteArray;
        include!("cxx-qt-lib/qguiapplication.h");
        /// Qt's application.
        type QGuiApplication = cxx_qt_lib::QGuiApplication;
        include!("cxx-qt-lib/qqmlapplicationengine.h");
        /// Qt's engine for QML.
        type QQmlApplicationEngine = cxx_qt_lib::QQmlApplicationEngine;
    }

    extern "Rust" {
        #[cxx_name = "addressArrived"]
        fn address_arrived(address: &QString);

        #[cxx_name = "sessionEnds"]
        fn session_ends();
    }

    #[namespace = "asyaforgit"]
    unsafe extern "C++" {
        include!("asya-for-git/shims/desktop.h");
        include!("asya-for-git/shims/frame.h");
        include!("asya-for-git/shims/pictures.h");
        include!("asya-for-git/shims/start.h");

        #[cxx_name = "setVariable"]
        fn set_variable(name: &QByteArray, value: &QByteArray);

        #[cxx_name = "dropVariable"]
        fn drop_variable(name: &QByteArray);

        #[cxx_name = "hearTheSessionEnd"]
        fn hear_the_session_end();

        #[cxx_name = "tellNatively"]
        fn tell_natively(title: &QString, text: &QString) -> bool;

        #[cxx_name = "newApplication"]
        fn new_application(program: &QByteArray) -> UniquePtr<QGuiApplication>;

        #[cxx_name = "secureEngine"]
        fn secure_engine(engine: Pin<&mut QQmlApplicationEngine>);

        #[cxx_name = "addPictures"]
        fn add_pictures(engine: Pin<&mut QQmlApplicationEngine>);

        #[cxx_name = "useNoIconTheme"]
        fn use_no_icon_theme();

        #[cxx_name = "platformName"]
        fn platform_name() -> QString;

        #[cxx_name = "hearAddresses"]
        fn hear_addresses();
    }
}

/// The window.
pub(crate) const MAIN: &str = "qrc:/qt/qml/AsyaForGit/qml/Window/Main.qml";
/// The window that says why there is no other.
pub(crate) const PROBLEM: &str = "qrc:/qt/qml/AsyaForGit/qml/Window/StartProblem.qml";

/// What Qt can fail at.
#[derive(Debug, thiserror::Error)]
pub(crate) enum QtError {
    #[error("Qt could not be started")]
    Application,
    #[error("the window could not be made")]
    Window,
    #[error("Qt ended with the number {0}")]
    Exit(i32),
}

fn address_arrived(address: &QString) {
    arrivals::take_address(&address.to_string());
}

/// On Qt's thread, which is to wait.
fn session_ends() {
    ending::session_ends();
}

/// Changes the environment of this program, through Qt: on Windows it reads another copy of it than Rust writes. Only while there is one thread.
pub(crate) fn set_variable(name: &str, value: Option<&str>) {
    match value {
        Some(value) => ffi::set_variable(&QByteArray::from(name), &QByteArray::from(value)),
        None => ffi::drop_variable(&QByteArray::from(name)),
    }
}

/// A message of the system's own, for when Qt can't show any. It waits until it is closed. False where there is none: on Linux.
pub(crate) fn tell_natively(title: &str, text: &str) -> bool {
    ffi::tell_natively(&QString::from(title), &QString::from(text))
}

/// The window system: "wayland", "xcb", "windows", "cocoa", "offscreen".
pub(crate) fn platform() -> String {
    ffi::platform_name().to_string()
}

/// Shows a window of ours until it is closed.
pub(crate) fn show(program: &OsStr, window: &str) -> Result<(), QtError> {
    // Without an application there is no engine, and nothing of ours is drawn.
    let mut app = ffi::new_application(&QByteArray::from(program.to_string_lossy().as_bytes()));
    let Some(mut app_ref) = app.as_mut() else { return Err(QtError::Application) };
    app_ref.as_mut().set_application_name(&QString::from("Asya for Git"));
    // By this name a desktop finds the entry of the app, with its icon.
    QGuiApplication::set_desktop_file_name(&QString::from(asya_for_git_system::APP_ID));
    ffi::use_no_icon_theme();
    ffi::hear_addresses();
    ffi::hear_the_session_end();
    tracing::info!(platform = platform(), "Qt runs");

    let mut engine = QQmlApplicationEngine::new();
    let Some(mut engine_ref) = engine.as_mut() else { return Err(QtError::Application) };
    ffi::secure_engine(engine_ref.as_mut());
    ffi::add_pictures(engine_ref.as_mut());
    let has_failed = Arc::new(AtomicBool::new(false));
    let failed = Arc::clone(&has_failed);
    let _heard = engine_ref.as_mut().on_object_creation_failed(move |_, _| failed.store(true, Ordering::Release));
    if window == MAIN {
        engine_ref.as_mut().set_initial_properties(&super::frame::first_properties());
    }
    engine_ref.load(&QUrl::from(window));
    if has_failed.load(Ordering::Acquire) {
        return Err(QtError::Window);
    }

    let number = app_ref.exec();
    // The objects of QML go before the application they live in.
    drop(engine);
    drop(app);
    if number == 0 { Ok(()) } else { Err(QtError::Exit(number)) }
}
