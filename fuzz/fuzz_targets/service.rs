//! Refusals, headers and patterns of a service. An own server can be anybody's.

#![no_main]

use asya_for_git_services::fuzzing;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    fuzzing::refusal(bytes);
    if let Ok(text) = std::str::from_utf8(bytes) {
        fuzzing::values(text);
        let (pattern, name) = text.split_once('\n').unwrap_or((text, ""));
        fuzzing::pattern(pattern, name);
    }
});
