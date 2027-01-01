//! Commits with messages and names of strangers.

#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| asya_for_git_git::fuzzing::log(bytes));
