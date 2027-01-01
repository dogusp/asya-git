//! The parsers of what git, ssh and the helper say, for the targets in `fuzz/`. Only there in such a build, and nothing of the app may use it.

use crate::{
    credential, prompt,
    wire::{Call, Reply},
};

/// A message between the helper and the app. A call that was read and is written again says the same.
///
/// # Panics
/// If it does not: that is what the target looks for.
pub fn wire(bytes: &[u8]) {
    if let Some(call) = Call::read(bytes)
        && let Some(written) = call.write()
    {
        // The length of the whole comes first, which whoever receives it takes away.
        let again = Call::read(&written[4..]).map(|again| again.request);
        assert_eq!(again, Some(call.request));
    }
    let _ = Reply::read(bytes);
}

/// What git writes to a credential helper.
pub fn credential(bytes: &[u8]) {
    let _ = credential::read(bytes);
}

/// What git and ssh ask through an askpass program.
pub fn prompt(text: &str) {
    for hint in [None, Some("none"), Some("confirm")] {
        let _ = prompt::read(text, hint);
    }
}
