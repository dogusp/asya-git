//! Windows: there is nothing to ask. `PATH` stands in the registry, and a program has it whoever starts it.

use std::{
    ffi::OsString,
    future::{Ready, ready},
};

pub(super) fn ask() -> Ready<Option<OsString>> {
    ready(None)
}
