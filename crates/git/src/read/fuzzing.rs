//! What a fuzz target gives to the parsers. Only there in such a build.

use super::{compare, config, content, log, merge, refs, remotes, stashes, status, worktrees};

pub(crate) fn status(bytes: &[u8]) {
    let _ = status::parse(bytes);
    let _ = status::parse_sizes(bytes);
}

pub(crate) fn log(bytes: &[u8]) {
    let _ = log::parse(bytes);
    let _ = log::parse_ids(bytes);
    let _ = log::parse_counts(bytes);
}

pub(crate) fn refs(bytes: &[u8]) {
    let _ = refs::parse_branches(bytes);
    let _ = refs::parse_tags(bytes);
    let _ = refs::parse_names(bytes);
    let _ = stashes::parse(bytes);
    let _ = worktrees::parse(bytes);
    let _ = remotes::parse_names(bytes);
    let _ = remotes::parse_address(bytes);
}

pub(crate) fn contents(bytes: &[u8]) {
    let _ = merge::parse(bytes, true);
    let _ = merge::parse(bytes, false);
    let _ = compare::parse(bytes);
    let _ = content::parse(bytes, 1024);
}

pub(crate) fn configuration(bytes: &[u8]) -> Vec<config::Entry> {
    config::parse_list(bytes).unwrap_or_default()
}
