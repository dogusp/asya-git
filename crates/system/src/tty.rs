//! Letting go of the terminal the app was started from, so that nothing it starts can ask there or be stopped there.
//!
//! Only a Mac needs it. On Linux every `git` has a session of its own, and a session has no terminal; on Windows the app has no console.

#[cfg(target_os = "macos")]
mod macos;

/// The app and all it starts from now on have no terminal. Ctrl+C in it still reaches the app.
///
/// # Errors
/// If there is one and the system does not let it go, as from the first program of a terminal.
#[cfg_attr(not(target_os = "macos"), expect(clippy::missing_const_for_fn, reason = "the same interface can fail on another system"))]
pub fn leave() -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    macos::leave()?;
    Ok(())
}
