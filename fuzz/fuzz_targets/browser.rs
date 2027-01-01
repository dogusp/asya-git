//! What the browser, or any program and page that knows the address, sends to the listener of a sign-in.

#![no_main]

use asya_for_git_auth::fuzzing;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|target: &str| {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    fuzzing::answer(path, query);
});
