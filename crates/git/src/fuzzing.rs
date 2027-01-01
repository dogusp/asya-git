//! The parsers of what git writes, for the targets in `fuzz/`. Only there in such a build, and nothing of the app may use it.

use crate::{read::fuzzing as read, trust};

/// `git status`, and the lengths of conflict marks.
pub fn status(bytes: &[u8]) {
    read::status(bytes);
}

/// Commits, ids and how far two branches are apart.
pub fn log(bytes: &[u8]) {
    read::log(bytes);
}

/// Branches, tags, stashes, worktrees and remotes.
pub fn refs(bytes: &[u8]) {
    read::refs(bytes);
}

/// `git merge-tree`, compared files and the content of one.
pub fn contents(bytes: &[u8]) {
    read::contents(bytes);
}

/// `git config --list`, what each setting means, and the list of a waiting rebase.
pub fn trust(bytes: &[u8]) {
    trust::fuzz(&read::configuration(bytes), bytes);
}
