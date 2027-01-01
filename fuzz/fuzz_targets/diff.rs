//! A patch of a strange repository: it is read or refused, and what was read can be turned into patches again.

#![no_main]

use asya_for_git_diff::{Limits, discard_patch, parse, stage_patch};
use asya_for_git_model::Chosen;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let Ok(files) = parse(bytes, &Limits::default()) else { return };
    for file in &files {
        for chosen in [Chosen::All, Chosen::Nothing, Chosen::Lines(vec![vec![0]])] {
            let _ = stage_patch(file, &chosen);
            let _ = discard_patch(file, &chosen);
        }
    }
});
