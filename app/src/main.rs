//! `asya-for-git`: the program. Everything it does is in the library.

// Without this Windows opens a console beside the window.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::process::ExitCode;

fn main() -> ExitCode {
    // The bridge's types and the QML module are in the library; this keeps the linker from leaving them out.
    cxx_qt::init_crate!(asya_for_git);
    asya_for_git::run()
}
