//! What git and ssh say to the helper, and the helper to the app.

#![no_main]

use asya_for_git_helper::{Ssh, fuzzing};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    fuzzing::wire(bytes);
    fuzzing::credential(bytes);
    if let Ok(text) = std::str::from_utf8(bytes) {
        fuzzing::prompt(text);
        let _ = Ssh::read(text);
    }
});
