//! Lets the first program come to the front.
#![allow(unsafe_code, reason = "Windows gives this right only through a call that Microsoft's crate has no safe form of")]

use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

/// Gives `program` the right that Windows gave this one when the user started it. Without it the window only blinks in the task bar.
pub(super) fn allow(program: u32) {
    // SAFETY: it takes a number, and one that is no program's is refused.
    if let Err(error) = unsafe { AllowSetForegroundWindow(program) } {
        tracing::debug!(%error, "the first window may not come to the front");
    }
}
