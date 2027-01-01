//! Which folders are watched where every folder wants a watch of its own.

use std::{
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
};

use crate::{
    event::Changes,
    place::{Layout, Side, Spot},
};

/// The names of submodules can have slashes, so their Git folders are looked for; not deeper than this.
const DEEPEST_MODULE: usize = 12;

/// What a folder has in it.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Inside {
    /// The folders that are watched as well.
    pub(crate) folders: Vec<PathBuf>,
    /// What it means that all this is there and nobody heard it come.
    pub(crate) changes: Changes,
}

/// Looks into `folder`, one of the repository's. Links are not followed: a repository's content could lead anywhere with them. One that is gone or
/// can't be read has nothing in it: `git` finds nothing there either.
pub(crate) fn inside(folder: &Path, layout: &Layout, is_ignored: impl Fn(&Path) -> bool) -> Inside {
    let mut inside = Inside::default();
    let (Some((side, rest)), Ok(entries)) = (layout.side(folder), fs::read_dir(folder)) else { return inside };
    let entries: Vec<_> = entries.flatten().map(|entry| (entry.path(), entry.file_type().is_ok_and(|kind| kind.is_dir()))).collect();
    if side == Side::Tree {
        inside.changes = Changes::WORKING_TREE;
        if entries.iter().any(|(path, is_folder)| !is_folder && path.file_name().is_some_and(|name| name == ".gitignore")) {
            inside.changes |= Changes::IGNORE_RULES;
        }
    } else {
        for path in entries.iter().map(|(path, _)| &**path).chain([folder]) {
            if let Spot::Git(changes) = layout.spot(path) {
                inside.changes |= changes;
            }
        }
    }
    let folders = entries.into_iter().filter(|(_, is_folder)| *is_folder).map(|(path, _)| path);
    inside.folders = if side == Side::Tree {
        // The Git folder has its own rules. It can be a repository without a tree that somebody keeps elsewhere, too.
        folders.filter(|path| layout.inner(path).is_some() && matters_in_tree(rest, path) && !is_ignored(path)).collect()
    } else {
        // A worktree in here has the rules of the tree.
        let is_in_module = is_git_folder(folder);
        folders.filter(|path| layout.inner(path).is_none() && matters_in_git(side, rest, path, is_in_module, layout.is_main())).collect()
    };
    inside
}

/// Whether the folder `path` in `outer`, a folder of the working tree, is watched. Of a repository inside only what tells of a commit is.
fn matters_in_tree(outer: &Path, path: &Path) -> bool {
    if outer.file_name().is_some_and(|name| name == ".git") {
        return path.file_name().is_some_and(|name| name == "logs" || name == "reftable");
    }
    !outer.iter().any(|part| part == ".git")
}

/// Whether the folder `path` in `outer`, a folder of one of the Git folders, is watched. `is_repository`: `outer` is a Git folder itself.
fn matters_in_git(side: Side, outer: &Path, path: &Path, is_repository: bool, is_main: bool) -> bool {
    let outer: Vec<_> = outer.iter().map(OsStr::to_string_lossy).collect();
    let outer: Vec<&str> = outer.iter().map(|part| &**part).collect();
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let is_of_own = side == Side::Own
        && match outer[..] {
            [] => matches!(&*name, "rebase-merge" | "rebase-apply" | "sequencer" | "info" | "reftable" | "refs" | "modules"),
            ["refs", ..] => true,
            // A submodule, or a part of a submodule's name.
            ["modules", ..] if is_repository => matches!(&*name, "logs" | "reftable" | "modules"),
            ["modules", ..] => outer.len() <= DEEPEST_MODULE && !is_part_of_module(&outer),
            _ => false,
        };
    let is_of_shared = (side == Side::Shared || is_main)
        && match outer[..] {
            [] => matches!(&*name, "info" | "reftable" | "refs" | "hooks" | "logs" | "worktrees"),
            ["refs", ..] | ["worktrees"] => true,
            ["logs"] => name == "refs",
            ["worktrees", _] => name == "reftable",
            _ => false,
        };
    is_of_own || is_of_shared
}

/// Whether it is the log or the refs of a submodule. A submodule of such a name has a Git folder of its own and does not come here.
fn is_part_of_module(outer: &[&str]) -> bool {
    outer.len() > 2 && matches!(outer.last(), Some(&("logs" | "reftable")))
}

/// Whether it is a Git folder, or is becoming one: `HEAD` comes last.
fn is_git_folder(folder: &Path) -> bool {
    ["HEAD", "objects"].iter().any(|name| folder.join(name).symlink_metadata().is_ok())
}

pub(crate) fn is_folder(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|found| found.is_dir())
}

/// Whether a folder that was moved here brought rules of what is ignored along.
pub(crate) fn brings_rules(folder: &Path, layout: &Layout, is_ignored: impl Fn(&Path) -> bool, is_over: impl Fn() -> bool) -> bool {
    let mut waiting = vec![folder.to_owned()];
    while let Some(folder) = waiting.pop() {
        let found = inside(&folder, layout, &is_ignored);
        if found.changes.contains(Changes::IGNORE_RULES) || is_over() {
            return true;
        }
        waiting.extend(found.folders);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make(root: &Path, folders: &[&str]) {
        for folder in folders {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
    }

    fn layout(root: &Path) -> Layout {
        Layout { worktree: Some(root.to_owned()), git_dir: root.join(".git"), common_dir: root.join(".git") }
    }

    /// All that is watched from `start` on.
    fn all(root: &Path, start: &str, layout: &Layout) -> Vec<String> {
        let mut waiting = vec![root.join(start)];
        let mut names = Vec::new();
        while let Some(folder) = waiting.pop() {
            waiting.extend(inside(&folder, layout, |path| path.ends_with("target")).folders);
            names.push(folder.strip_prefix(root).unwrap().to_str().unwrap().replace('\\', "/"));
        }
        names.sort();
        names
    }

    #[test]
    fn the_tree_without_what_is_ignored() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        make(root, &[".git/objects/ab", "a/b/c", "d", "target/debug/deps", "libs/rope/.git/objects", "libs/rope/.git/logs/refs"]);
        assert_eq!(
            all(root, "", &layout(root)),
            ["", "a", "a/b", "a/b/c", "d", "libs", "libs/rope", "libs/rope/.git", "libs/rope/.git/logs"]
        );
    }

    #[test]
    fn only_what_matters_of_the_git_folder() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let of_module = ["objects", "logs/refs", "refs/heads", "modules/inner/objects"];
        make(root, &[".git/objects/ab", ".git/refs/heads/fix", ".git/logs/refs/heads", ".git/hooks", ".git/lfs/tmp"]);
        make(root, &[".git/worktrees/w/logs", ".git/worktrees/v/reftable"]);
        make(root, &of_module.map(|name| format!(".git/modules/libs/rope/{name}")).each_ref().map(|name| &**name));
        let expected = [
            ".git",
            ".git/hooks",
            ".git/logs",
            ".git/logs/refs",
            ".git/modules",
            ".git/modules/libs",
            ".git/modules/libs/rope",
            ".git/modules/libs/rope/logs",
            ".git/modules/libs/rope/modules",
            ".git/modules/libs/rope/modules/inner",
            ".git/refs",
            ".git/refs/heads",
            ".git/refs/heads/fix",
            ".git/worktrees",
            ".git/worktrees/v",
            ".git/worktrees/v/reftable",
            ".git/worktrees/w",
        ];
        assert_eq!(all(root, ".git", &layout(root)), expected);
    }

    #[test]
    fn a_linked_worktree_has_submodules_of_its_own() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        make(root, &["w", ".git/worktrees/w/modules/rope/objects", ".git/worktrees/w/modules/rope/logs", ".git/worktrees/w/rebase-merge"]);
        make(root, &[".git/modules/rope/objects"]);
        let linked = Layout { worktree: Some(root.join("w")), git_dir: root.join(".git/worktrees/w"), common_dir: root.join(".git") };
        let expected = [
            ".git/worktrees/w",
            ".git/worktrees/w/modules",
            ".git/worktrees/w/modules/rope",
            ".git/worktrees/w/modules/rope/logs",
            ".git/worktrees/w/rebase-merge",
        ];
        assert_eq!(all(root, ".git/worktrees/w", &linked), expected);
        assert!(!all(root, ".git", &linked).contains(&".git/modules".to_owned()));
    }

    #[test]
    fn a_worktree_in_the_shared_folder_has_the_rules_of_a_tree() {
        for shared in ["p", "p/.git"] {
            let root = tempfile::tempdir().unwrap();
            let root = root.path();
            let common = root.join(shared);
            make(&common, &["objects", "refs/heads", "worktrees/main", "main/src/deep", "other/src"]);
            let layout = Layout { worktree: Some(common.join("main")), git_dir: common.join("worktrees/main"), common_dir: common.clone() };
            assert_eq!(all(&common, "main", &layout), ["main", "main/src", "main/src/deep"]);
            assert_eq!(all(&common, "", &layout), ["", "refs", "refs/heads", "worktrees", "worktrees/main"]);
        }
    }

    #[test]
    fn what_is_there_already_is_told() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        make(root, &["a", "b", ".git/info", ".git/logs/refs", ".git/refs/heads"]);
        for file in ["a/.gitignore", "b/one.txt", ".git/info/exclude", ".git/logs/refs/stash"] {
            fs::write(root.join(file), "").unwrap();
        }
        let changes = |folder: &str| inside(&root.join(folder), &layout(root), |_| false).changes;
        assert_eq!(changes("a"), Changes::WORKING_TREE | Changes::IGNORE_RULES);
        assert_eq!(changes("b"), Changes::WORKING_TREE);
        assert_eq!(changes(".git/info"), Changes::WORKING_TREE | Changes::IGNORE_RULES);
        assert_eq!(changes(".git/logs/refs"), Changes::REFS);
        assert_eq!(changes(".git/refs/heads"), Changes::REFS);
        assert_eq!(changes("nothing"), Changes::NONE);
    }

    #[test]
    fn a_moved_folder_can_bring_rules() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        make(root, &["a/deep", "b/deep", "b/target"]);
        fs::write(root.join("a/deep/.gitignore"), "").unwrap();
        fs::write(root.join("b/target/.gitignore"), "").unwrap();
        let brings = |folder: &str| brings_rules(&root.join(folder), &layout(root), |path| path.ends_with("target"), || false);
        assert!(brings("a") && !brings("b"));
    }

    #[cfg(unix)]
    #[test]
    fn links_lead_nowhere() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        make(root, &["a", ".git"]);
        std::os::unix::fs::symlink("/", root.join("a/all")).unwrap();
        std::os::unix::fs::symlink(root, root.join("again")).unwrap();
        assert_eq!(all(root, "", &layout(root)), ["", "a"]);
    }
}
