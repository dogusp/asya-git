//! What of the environment is kept from Qt. It is taken out once, at the very start: later, other threads read it.
//!
//! And what the environment lacks on a Mac: the `PATH` of the user's shell.

use std::{ffi::OsString, sync::OnceLock};

use asya_for_git_core::Install;
use asya_for_git_system::login;
use tokio::runtime::Handle;

/// They would load libraries or QML from elsewhere. The last one is no danger but a mend: collecting garbage step by step, Qt 6.12.1 now and then
/// takes functions from objects that are still there (seen in Asya Mail), and 0 collects in one go.
const KEPT: [&str; 8] = [
    "QT_PLUGIN_PATH",
    "QT_QPA_PLATFORM_PLUGIN_PATH",
    "QT_QPA_PLATFORMTHEME",
    "QT_QPA_GENERIC_PLUGINS",
    "QML_IMPORT_PATH",
    "QML2_IMPORT_PATH",
    "QML_PLUGIN_PATH",
    GARBAGE,
];
const GARBAGE: &str = "QV4_GC_TIMELIMIT";

static BEFORE: OnceLock<Vec<(&'static str, Option<OsString>)>> = OnceLock::new();

/// Takes them out. `set` changes the environment of this program: to a value, or to nothing. No other thread may run yet.
pub(crate) fn keep_from_qt(set: impl Fn(&str, Option<&str>)) {
    let before = KEPT.map(|name| (name, std::env::var_os(name)));
    if BEFORE.set(before.into()).is_ok() {
        for name in KEPT {
            set(name, (name == GARBAGE).then_some("0"));
        }
    }
}

/// What the environment of another program has to have in place of ours, so that it is as the user has it: a value, or none to take the variable
/// out. For the editor, the terminal and every other program that the user starts from here.
#[must_use]
pub fn of_the_user() -> &'static [(&'static str, Option<OsString>)] {
    BEFORE.get().map_or(&[], Vec::as_slice)
}

/// Asks for the `PATH` of the user where the session doesn't have it. The window doesn't wait for it; whoever first needs git does.
pub(crate) fn look_for_programs(runtime: &Handle) {
    login::begin(runtime);
    Install::path_comes_from(login::path);
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    #[test]
    fn all_are_taken_out_once_and_known_afterwards() {
        let changes = RefCell::new(Vec::new());
        let set = |name: &str, value: Option<&str>| changes.borrow_mut().push((name.to_owned(), value.map(str::to_owned)));
        keep_from_qt(set);
        keep_from_qt(set);
        let changes = changes.into_inner();
        assert_eq!(changes.len(), KEPT.len(), "a second time would forget what the user had");
        assert!(changes.contains(&("QT_PLUGIN_PATH".into(), None)) && changes.contains(&(GARBAGE.into(), Some("0".into()))));
        let wanted: Vec<_> = KEPT.iter().map(|name| (*name, std::env::var_os(name))).collect();
        assert_eq!(of_the_user(), wanted);
    }
}
