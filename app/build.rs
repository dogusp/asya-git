//! Builds the QML module `AsyaForGit`: the bridge's objects, the C++ shims, the QML files, fonts and icons, all of it inside the program.
//!
//! Qt is found by `qmake6`; `QMAKE` names another one. Beside Qt's own development files this needs, on Linux, the private headers of Qt Gui
//! (`qpa/qplatformnativeinterface.h`, for the surface of a window: Fedora `qt6-qtbase-private-devel`, Debian `qt6-base-private-dev`),
//! libwayland-client and libxcb. A program built against private headers runs with that minor version of Qt alone, which the packages see to.

// A build that can't go on ends with the reason.
#![allow(clippy::panic)]

use std::{
    path::{Path, PathBuf},
    process::Command,
};

use cxx_qt_build::{CxxQtBuilder, QmlFile, QmlModule};

include!("qml_module.rs");

/// The compiled resources of the program for Windows (icon, version, manifest), which the packaging makes and names here.
const WINDOWS_RESOURCE: &str = "ASYA_FOR_GIT_WINDOWS_RESOURCE";

fn main() {
    // The system the program is for, not the one that builds it.
    let system = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    println!("cargo::rerun-if-changed=qml_module.rs");
    println!("cargo::rerun-if-changed=shims");
    let private = match system.as_str() {
        "linux" => {
            println!("cargo::rustc-link-lib=wayland-client");
            println!("cargo::rustc-link-lib=xcb");
            private_headers()
        }
        "macos" => {
            println!("cargo::rustc-link-lib=framework=AppKit");
            Vec::new()
        }
        "windows" => {
            println!("cargo::rustc-link-lib=dwmapi");
            println!("cargo::rustc-link-lib=user32");
            println!("cargo::rustc-link-lib=ole32");
            println!("cargo::rustc-link-lib=shell32");
            Vec::new()
        }
        other => panic!("Asya for Git has no window frame for {other}"),
    };

    let files = QML_FILES.iter().map(|&(path, is_singleton)| QmlFile::from(path).singleton(is_singleton));
    let module = QmlModule::new(QML_URI).version(1, 0).qml_files(files).depends([
        "QtQuick",
        "QtQuick.Window",
        "QtQml.Models",
        "QtQuick.Templates",
        "QtQuick.Effects",
    ]);
    let builder = CxxQtBuilder::new_qml_module(module)
        .qt_module("Gui")
        .qt_module("Quick")
        // The engine's way to the network, which is closed.
        .qt_module("Network")
        .files(BRIDGE_FILES.iter().copied())
        .cpp_files(SHIM_FILES.iter().chain(system_shims(&system)).copied())
        .qrc_resources(RESOURCES.iter().copied());
    let is_msvc = std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|env| env == "msvc");
    // SAFETY: the closure adds folders to look for headers in and the encoding of the sources, which the build of cxx-qt does not depend on.
    #[allow(unsafe_code)]
    let builder = unsafe {
        builder.cc_builder(|compiler| {
            compiler.includes(&private);
            // What Qt makes of the QML is UTF-8, which this compiler takes for the system's own code page (see `shims/start.cpp`).
            if is_msvc {
                compiler.flag("/utf-8");
            }
        })
    };
    builder.build();

    println!("cargo::rerun-if-env-changed={WINDOWS_RESOURCE}");
    if system == "windows"
        && let Ok(resource) = std::env::var(WINDOWS_RESOURCE)
    {
        println!("cargo::rerun-if-changed={resource}");
        println!("cargo::rustc-link-arg-bins={resource}");
        println!("cargo::rustc-link-arg-bins=/MANIFEST:NO");
    }
}

/// What `qmake -query` says.
fn qt(name: &str) -> String {
    println!("cargo::rerun-if-env-changed=QMAKE");
    let programs = std::env::var("QMAKE").map_or_else(|_| vec!["qmake6".to_owned(), "qmake".to_owned()], |program| vec![program]);
    programs
        .iter()
        .find_map(|program| {
            let output = Command::new(program).args(["-query", name]).output().ok().filter(|output| output.status.success())?;
            String::from_utf8(output.stdout).ok()
        })
        .unwrap_or_else(|| panic!("Qt was not found: none of {programs:?} answers; set QMAKE"))
        .trim()
        .to_owned()
}

/// The folders of Qt Gui's private headers: the one that holds `qpa`, and the one above it.
fn private_headers() -> Vec<PathBuf> {
    let folder = Path::new(&qt("QT_INSTALL_HEADERS")).join("QtGui").join(qt("QT_VERSION"));
    let inner = folder.join("QtGui");
    assert!(
        inner.join("qpa/qplatformnativeinterface.h").is_file(),
        "Qt's private headers are missing below {}: install qt6-qtbase-private-devel (Fedora) or qt6-base-private-dev (Debian)",
        inner.display()
    );
    vec![folder, inner]
}
