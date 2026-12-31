//! The bridge to Qt: the objects that QML sees, and the few things of Qt that only C++ reaches (`app/shims/`). An object holds what QML draws and
//! hands on what the user does; everything is decided outside of here.
//!
//! The code that cxx-qt makes for them needs `unsafe`. It is allowed here and nowhere else in the app.

#![allow(unsafe_code)]
// The generated code declares items `pub` that nobody outside sees, and boxes what C++ holds.
#![allow(unreachable_pub, clippy::unnecessary_box_returns)]
// For QML a function belongs to its object even when it needs nothing of it.
#![allow(clippy::unused_self)]

mod commands;
pub(crate) mod frame;
mod notices;
mod pictures;
mod session;
mod shell;
mod shortcuts;
pub(crate) mod start;
pub(crate) mod values;
