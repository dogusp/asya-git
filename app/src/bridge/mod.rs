//! The bridge to Qt: the objects that QML sees, and the few things of Qt that only C++ reaches (`app/shims/`). An object holds what QML draws and
//! hands on what the user does; everything is decided outside of here.
//!
//! The code that cxx-qt makes for them needs `unsafe`. It is allowed here and nowhere else in the app.

#![allow(unsafe_code)]
// The generated code declares items `pub` that nobody outside sees, and boxes what C++ holds.
#![allow(unreachable_pub, clippy::unnecessary_box_returns)]
// For QML a function belongs to its object even when it needs nothing of it.
#![allow(clippy::unused_self)]

mod about;
mod accounts;
mod asked;
mod at_service;
mod branch_choices;
#[allow(clippy::fn_params_excessive_bools, reason = "one for each box of the filter")]
mod change_list;
mod checked_out;
mod cloner;
#[allow(clippy::float_cmp, reason = "what cxx-qt makes: a property that is set to the same value is not told again")]
mod code_line;
mod commands;
mod commit_box;
mod commit_details;
mod commit_list;
mod commit_wording;
mod diff_list;
mod folder_picker;
pub(crate) mod frame;
mod git_choice;
mod git_form;
mod identity;
mod item_list;
mod join_preview;
mod mentions;
mod notices;
mod other_editor;
mod pictures;
mod preferences;
mod program_choice;
mod publisher;
mod pull_preview;
mod questions;
mod remote_button;
mod remote_list;
mod repository;
mod repository_finder;
mod repository_list;
mod repository_maker;
mod repository_settings;
mod session;
mod shell;
mod shortcuts;
mod sign_in;
pub(crate) mod start;
mod stashed;
pub(crate) mod values;
