//! The window itself: where it stands, how wide its panes are, and its buttons.

pub(crate) mod buttons;
#[cfg(target_os = "linux")]
pub(crate) mod desktop;
pub(crate) mod panes;
pub(crate) mod place;
