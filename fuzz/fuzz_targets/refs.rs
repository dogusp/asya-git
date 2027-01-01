//! Branches, tags, stashes, worktrees and remotes.

#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| asya_for_git_git::fuzzing::refs(bytes));
