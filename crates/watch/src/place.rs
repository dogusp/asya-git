//! What a path means for a repository. Nothing here looks at the disk, except for finding where the folders really are.

use std::{
    ffi::OsStr,
    io,
    path::{Path, PathBuf},
};

use asya_for_git_model::RepoPath;

use crate::{event::Changes, system};

/// The folders of a repository, as `git rev-parse` gives them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    /// The root of the working tree. None for a bare repository.
    pub worktree: Option<PathBuf>,
    /// The Git folder of this worktree (`--git-dir`).
    pub git_dir: PathBuf,
    /// The Git folder that all worktrees share (`--git-common-dir`). The same as `git_dir` in the main one.
    pub common_dir: PathBuf,
}

/// The folder of a repository that something belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Side {
    /// This worktree's Git folder.
    Own,
    /// The one all worktrees share.
    Shared,
    /// The working tree.
    Tree,
}

/// What a path is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Spot<'a> {
    /// One of the folders themselves.
    Root,
    /// Something in a Git folder, which means these changes, or none.
    Git(Changes),
    /// Something in the working tree, by its path from the root.
    Tree(&'a Path),
    /// Nothing of this repository.
    Elsewhere,
}

impl Layout {
    /// The same with the real paths, without links: the system may tell changes by those.
    pub(crate) fn real(&self) -> io::Result<Self> {
        Ok(Self {
            worktree: self.worktree.as_deref().map(Path::canonicalize).transpose()?,
            git_dir: self.git_dir.canonicalize()?,
            common_dir: self.common_dir.canonicalize()?,
        })
    }

    /// Each folder once.
    pub(crate) fn roots(&self) -> Vec<&Path> {
        let mut roots: Vec<&Path> = self.worktree.as_deref().into_iter().chain([&*self.git_dir, &*self.common_dir]).collect();
        roots.sort_unstable();
        roots.dedup();
        roots
    }

    /// The folders that have all others in them.
    pub(crate) fn outer_roots(&self) -> Vec<&Path> {
        let roots = self.roots();
        roots.iter().copied().filter(|root| !roots.iter().any(|other| other != root && root.starts_with(other))).collect()
    }

    pub(crate) fn is_git_folder(&self, path: &Path) -> bool {
        path == self.git_dir || path == self.common_dir
    }

    /// To which of the folders a path belongs, and its path from there. They can lie in each other in any order: the Git folder in the working
    /// tree, or worktrees in a bare repository. The deepest one counts.
    pub(crate) fn side<'a>(&self, path: &'a Path) -> Option<(Side, &'a Path)> {
        let own = path.strip_prefix(&self.git_dir).ok().map(|rest| (Side::Own, rest));
        let shared = path.strip_prefix(&self.common_dir).ok().map(|rest| (Side::Shared, rest));
        let tree = self.worktree.as_deref().and_then(|root| path.strip_prefix(root).ok()).map(|rest| (Side::Tree, rest));
        // Of equal ones the first is taken: in the main worktree its own Git folder is the shared one, too.
        [own, shared, tree].into_iter().flatten().min_by_key(|(_, rest)| rest.components().count())
    }

    /// Whether this worktree's Git folder is the one all worktrees share.
    pub(crate) fn is_main(&self) -> bool {
        self.git_dir == self.common_dir
    }

    /// The path from the root of something in the working tree that does not belong to this repository's own Git folders.
    pub(crate) fn inner<'a>(&self, path: &'a Path) -> Option<&'a Path> {
        self.side(path).and_then(|(side, rest)| (side == Side::Tree).then_some(rest))
    }

    pub(crate) fn spot<'a>(&self, path: &'a Path) -> Spot<'a> {
        if self.is_git_folder(path) || self.worktree.as_deref() == Some(path) {
            return Spot::Root;
        }
        match self.side(path) {
            Some((Side::Own, rest)) => Spot::Git(in_git_folder(rest, true, self.is_main())),
            Some((Side::Shared, rest)) => Spot::Git(in_git_folder(rest, false, true)),
            Some((Side::Tree, rest)) => in_tree(rest),
            None => Spot::Elsewhere,
        }
    }
}

/// `is_own`: it is this worktree's Git folder. `is_shared`: it is the one all worktrees share.
fn in_git_folder(path: &Path, is_own: bool, is_shared: bool) -> Changes {
    let parts: Vec<_> = path.iter().map(OsStr::to_string_lossy).collect();
    let parts: Vec<&str> = parts.iter().map(|part| &**part).collect();
    // Git writes such a file beside another one and gives it that one's name at the end.
    #[allow(clippy::case_sensitive_file_extension_comparisons, reason = "git writes it like this")]
    if parts.last().is_some_and(|name| name.ends_with(".lock")) {
        return Changes::NONE;
    }
    let mut changes = Changes::NONE;
    if is_own {
        changes |= match parts[..] {
            [
                "HEAD" | "MERGE_HEAD" | "MERGE_MSG" | "SQUASH_MSG" | "CHERRY_PICK_HEAD" | "REVERT_HEAD" | "REBASE_HEAD" | "BISECT_LOG"
                | "BISECT_START",
            ]
            | ["rebase-merge" | "rebase-apply" | "sequencer", ..] => Changes::HEAD,
            ["index"] => Changes::INDEX,
            ["config.worktree"] | ["info", "sparse-checkout"] => Changes::CONFIGURATION,
            ["FETCH_HEAD"] | ["refs", ..] => Changes::REFS,
            // Here HEAD is one ref among the others.
            ["reftable", ..] => Changes::REFS | Changes::HEAD,
            // A submodule's commit is a change of the working tree around it. Each worktree has its own submodules.
            ["modules", .., "HEAD" | "index" | "logs" | "reftable" | "tables.list"] => Changes::WORKING_TREE,
            _ => Changes::NONE,
        };
    }
    if is_shared {
        changes |= match parts[..] {
            // A stash that is not the newest stands only in the log of its ref.
            ["refs", ..] | ["packed-refs" | "shallow"] | ["logs", "refs", "stash"] => Changes::REFS,
            // The main worktree's HEAD is in it, too.
            ["reftable", ..] if !is_own => Changes::REFS | Changes::WORKTREES,
            ["config"] | ["info", "attributes"] | ["hooks", ..] => Changes::CONFIGURATION,
            ["info", "exclude"] => Changes::IGNORE_RULES | Changes::WORKING_TREE,
            ["worktrees"] | ["worktrees", _] | ["worktrees", _, "HEAD" | "gitdir" | "locked"] | ["worktrees", _, "reftable", ..] => {
                Changes::WORKTREES
            }
            // The main worktree, seen from another one.
            ["HEAD"] if !is_own => Changes::WORKTREES,
            _ => Changes::NONE,
        };
    }
    changes
}

fn in_tree(path: &Path) -> Spot<'_> {
    let mut parts = path.iter();
    if !parts.any(|part| part == ".git") {
        return Spot::Tree(path);
    }
    let rest: Vec<_> = parts.collect();
    if path.as_os_str() == ".git" {
        // The file that leads from a linked worktree to its Git folder.
        return Spot::Git(Changes::CONFIGURATION);
    }
    // A repository in this one: to `git status` it is a submodule or an untracked folder.
    match rest[..] {
        [] => Spot::Git(Changes::WORKING_TREE),
        // The log comes with the first commit.
        [name] if ["HEAD", "index", "logs", "reftable"].iter().any(|known| name == *known) => Spot::Git(Changes::WORKING_TREE),
        [folder, name] if (folder == "logs" && name == "HEAD") || (folder == "reftable" && name == "tables.list") => {
            Spot::Git(Changes::WORKING_TREE)
        }
        _ => Spot::Git(Changes::NONE),
    }
}

/// The path as Git writes it. None if Git can't have it.
pub(crate) fn repo_path(path: &Path) -> Option<RepoPath> {
    let mut whole = Vec::with_capacity(path.as_os_str().len());
    for part in path {
        if !whole.is_empty() {
            whole.push(b'/');
        }
        whole.extend_from_slice(&system::bytes(part)?);
    }
    RepoPath::new(whole).ok()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn main() -> Layout {
        Layout { worktree: Some("/r".into()), git_dir: "/r/.git".into(), common_dir: "/r/.git".into() }
    }

    fn linked() -> Layout {
        Layout { worktree: Some("/w".into()), git_dir: "/r/.git/worktrees/w".into(), common_dir: "/r/.git".into() }
    }

    /// `git clone --bare … /p`, `git worktree add /p/main`.
    fn inside_the_shared() -> Layout {
        Layout { worktree: Some("/p/main".into()), git_dir: "/p/worktrees/main".into(), common_dir: "/p".into() }
    }

    /// The same with a bare repository of the name `.git`.
    fn inside_dot_git() -> Layout {
        Layout { worktree: Some("/p/.git/main".into()), git_dir: "/p/.git/worktrees/main".into(), common_dir: "/p/.git".into() }
    }

    fn git(layout: &Layout, path: &str) -> Changes {
        match layout.spot(Path::new(path)) {
            Spot::Git(changes) => changes,
            other => panic!("{path}: {other:?}"),
        }
    }

    #[test]
    fn the_main_worktree() {
        let layout = main();
        for (path, changes) in [
            ("HEAD", Changes::HEAD),
            ("MERGE_HEAD", Changes::HEAD),
            ("rebase-merge", Changes::HEAD),
            ("rebase-merge/msgnum", Changes::HEAD),
            ("sequencer/todo", Changes::HEAD),
            ("index", Changes::INDEX),
            ("refs/heads/fix/bow", Changes::REFS),
            ("refs/stash", Changes::REFS),
            ("logs/refs/stash", Changes::REFS),
            ("packed-refs", Changes::REFS),
            ("FETCH_HEAD", Changes::REFS),
            ("reftable/tables.list", Changes::REFS | Changes::HEAD),
            ("config", Changes::CONFIGURATION),
            ("hooks/pre-commit", Changes::CONFIGURATION),
            ("info/exclude", Changes::IGNORE_RULES | Changes::WORKING_TREE),
            ("worktrees/w", Changes::WORKTREES),
            ("worktrees/w/HEAD", Changes::WORKTREES),
            ("modules/libs/rope/HEAD", Changes::WORKING_TREE),
            ("modules/libs/rope/logs/HEAD", Changes::WORKING_TREE),
        ] {
            assert_eq!(git(&layout, &format!("/r/.git/{path}")), changes, "{path}");
        }
    }

    #[test]
    fn what_cant_matter_is_nothing() {
        for path in [
            "objects/ab/cdef",
            "objects/pack/tmp_pack_1",
            "index.lock",
            "HEAD.lock",
            "refs/heads/main.lock",
            "logs/HEAD",
            "logs/refs/heads/main",
            "lfs/tmp/123",
            "COMMIT_EDITMSG",
            "ORIG_HEAD",
            "gc.pid",
            "worktrees/w/index",
            "worktrees/w/logs/HEAD",
            "modules/rope/objects/ab/cd",
            "modules/rope/index.lock",
        ] {
            assert_eq!(git(&main(), &format!("/r/.git/{path}")), Changes::NONE, "{path}");
        }
    }

    #[test]
    fn a_linked_worktree_has_its_own_and_the_shared() {
        let layout = linked();
        for (path, changes) in [
            ("worktrees/w/HEAD", Changes::HEAD),
            ("worktrees/w/index", Changes::INDEX),
            ("worktrees/w/rebase-merge/done", Changes::HEAD),
            ("worktrees/other/HEAD", Changes::WORKTREES),
            ("HEAD", Changes::WORKTREES),
            ("index", Changes::NONE),
            ("MERGE_HEAD", Changes::NONE),
            ("refs/heads/main", Changes::REFS),
            ("config", Changes::CONFIGURATION),
            ("reftable/tables.list", Changes::REFS | Changes::WORKTREES),
            ("worktrees/w/reftable/tables.list", Changes::REFS | Changes::HEAD),
            ("worktrees/other/reftable/tables.list", Changes::WORKTREES),
            ("worktrees/w/modules/libs/rope/logs/HEAD", Changes::WORKING_TREE),
            ("worktrees/other/modules/libs/rope/HEAD", Changes::NONE),
            ("modules/libs/rope/HEAD", Changes::NONE),
        ] {
            assert_eq!(git(&layout, &format!("/r/.git/{path}")), changes, "{path}");
        }
        assert_eq!(git(&layout, "/w/.git"), Changes::CONFIGURATION);
        assert_eq!(layout.spot(Path::new("/w/src/bow.c")), Spot::Tree(Path::new("src/bow.c")));
        assert_eq!(layout.spot(Path::new("/r/src/bow.c")), Spot::Elsewhere);
    }

    #[test]
    fn a_worktree_can_lie_in_the_shared_folder() {
        for (layout, shared) in [(inside_the_shared(), "/p"), (inside_dot_git(), "/p/.git")] {
            let path = |inner: &str| PathBuf::from(format!("{shared}/{inner}"));
            assert_eq!(layout.spot(&path("main")), Spot::Root);
            assert_eq!(layout.spot(&path("main/refs/bow.c")), Spot::Tree(Path::new("refs/bow.c")));
            assert_eq!(layout.inner(&path("main/bow.c")), Some(Path::new("bow.c")));
            assert_eq!(layout.spot(&path("main/.git")), Spot::Git(Changes::CONFIGURATION));
            assert_eq!(layout.spot(&path("worktrees/main/HEAD")), Spot::Git(Changes::HEAD));
            assert_eq!(layout.spot(&path("refs/heads/main")), Spot::Git(Changes::REFS));
            assert_eq!(layout.spot(&path("other/bow.c")), Spot::Git(Changes::NONE));
            assert_eq!(layout.outer_roots(), [Path::new(shared)]);
        }
    }

    #[test]
    fn the_tree_and_what_is_beside_it() {
        let layout = main();
        assert_eq!(layout.spot(Path::new("/r/a/b.c")), Spot::Tree(Path::new("a/b.c")));
        assert_eq!(layout.spot(Path::new("/r/.gitignore")), Spot::Tree(Path::new(".gitignore")));
        for root in ["/r", "/r/.git"] {
            assert_eq!(layout.spot(Path::new(root)), Spot::Root);
        }
        for path in ["/", "/ra", "/other/b.c"] {
            assert_eq!(layout.spot(Path::new(path)), Spot::Elsewhere);
        }
    }

    #[test]
    fn a_repository_inside() {
        let layout = main();
        for path in [
            "/r/libs/rope/.git",
            "/r/libs/rope/.git/HEAD",
            "/r/libs/rope/.git/index",
            "/r/libs/rope/.git/logs/HEAD",
            "/r/libs/rope/.git/reftable/tables.list",
        ] {
            assert_eq!(git(&layout, path), Changes::WORKING_TREE, "{path}");
        }
        assert_eq!(git(&layout, "/r/libs/rope/.git/objects/ab"), Changes::NONE);
        assert_eq!(git(&layout, "/r/libs/rope/.git/refs/heads/index"), Changes::NONE);
        assert_eq!(layout.inner(Path::new("/r/libs/rope/.git")), Some(Path::new("libs/rope/.git")));
        assert_eq!(layout.inner(Path::new("/r/.git/HEAD")), None);
    }

    #[test]
    fn a_bare_repository_has_no_tree() {
        let layout = Layout { worktree: None, git_dir: "/b.git".into(), common_dir: "/b.git".into() };
        assert_eq!(git(&layout, "/b.git/refs/heads/main"), Changes::REFS);
        assert_eq!(layout.spot(Path::new("/c")), Spot::Elsewhere);
        assert_eq!(layout.outer_roots(), [Path::new("/b.git")]);
    }

    #[test]
    fn a_folder_inside_another_needs_no_watch_of_its_own() {
        assert_eq!(main().outer_roots(), [Path::new("/r")]);
        assert_eq!(linked().outer_roots(), [Path::new("/r/.git"), Path::new("/w")]);
        assert_eq!(linked().roots().len(), 3);
    }

    #[test]
    fn a_path_is_written_as_git_does() {
        assert_eq!(repo_path(Path::new("a/b c/ş")).unwrap().as_bytes(), "a/b c/ş".as_bytes());
        assert_eq!(repo_path(Path::new("")), None);
    }

    proptest! {
        #[test]
        fn any_path_has_a_place(parts in proptest::collection::vec("[a-zA-Z._]{1,8}|HEAD|refs|index|\\.git|worktrees|modules", 0..6)) {
            for layout in [main(), linked(), inside_the_shared(), inside_dot_git()] {
                for root in ["/r", "/w", "/r/.git", "/", "/p", "/p/main", "/p/.git", "/p/.git/main"] {
                    let path = parts.iter().fold(PathBuf::from(root), |path, part| path.join(part));
                    if let Spot::Tree(rest) = layout.spot(&path) {
                        prop_assert_eq!(layout.worktree.as_ref().unwrap().join(rest), path.clone());
                        prop_assert!(!rest.starts_with(".git"));
                    }
                    let is_in_tree = layout.worktree.as_ref().is_some_and(|tree| path.starts_with(tree) && path != *tree);
                    let is_in_git = path.starts_with(layout.worktree.as_ref().unwrap().join(".git"));
                    if is_in_tree && !is_in_git {
                        prop_assert!(layout.inner(&path).is_some());
                    }
                }
            }
        }
    }
}
