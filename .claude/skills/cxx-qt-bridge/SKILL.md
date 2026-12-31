---
name: cxx-qt-bridge
description: "How Asya for Git connects its Rust core to Qt Quick with cxx-qt: QObjects, view modules, list models, threads, the build. Read before touching app/src or adding anything QML calls."
---

# The cxx-qt bridge

The API of `cxx-qt` changes between minor versions: pin one in `Cargo.toml` and check every pattern against the book of that version
(https://kdab.github.io/cxx-qt/book/). The shape below is the one that proved itself in Asya Mail.

## Shape
- One `#[cxx_qt::bridge]` module per exposed object in `app/src/bridge/`: properties for what the view binds, invokables that turn an action
  into a core command, signals for one-off notices.
- Next to each a plain-Rust **view module**: what the properties show, computed from the core's events, and what the invokables send. It is
  tested without Qt. The QObject only copies, and emits a change only for what changed.
- Lists are `QAbstractListModel`s changed through the begin/end pairs, never by a reset for a small change. History, file lists and diffs
  are windows onto the core: the rows near the viewport, never everything.

## Threads
- Qt's main thread owns every QObject; the core runs on Tokio. Events arrive through `qt_thread().queue(...)`.
- Invokables never block: they send a command and return. An answer for a repository or commit no longer shown is dropped.

## Rules
- What the interface shows is decided in the view modules, what happens to a repository in the core, nothing in QML.
- Strings cross as `QString`, ids as integers or strings, never pointers. A path that is not UTF-8 crosses as an id with a text to show.
- Stand-ins for QML tests have exactly the members of the real object, and a test checks it.
- `build.rs` uses `CxxQtBuilder`; `cargo build` builds everything, no CMake.
