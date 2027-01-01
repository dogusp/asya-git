//! The configuration of a strange repository, and what in it would start something.

#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| asya_for_git_git::fuzzing::trust(bytes));
