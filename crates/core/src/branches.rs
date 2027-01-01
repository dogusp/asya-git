//! The branches as the foldout shows them: the default one, recent ones, all others.

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
    time::SystemTime,
};

use asya_for_git_git::Refs;
use asya_for_git_model::{Branch, BranchName, Head, ObjectId, RefName, RemoteName, Stash, StashOrigin, Upstream};

/// So many stand under "Recent branches".
const RECENT: usize = 5;

/// A branch in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchRow {
    /// Its full name: what it is known by, and what commands take.
    pub reference: RefName,
    /// For people: `longer-bow`, `origin/longer-bow`.
    pub name: String,
    /// The branch here; none for one that is only at a remote.
    pub local: Option<BranchName>,
    /// Its newest commit.
    pub tip: ObjectId,
    /// When that was made.
    pub committed: SystemTime,
    /// What it follows.
    pub upstream: Option<Upstream>,
    /// It is checked out here.
    pub is_current: bool,
    /// Another worktree has it out, in this folder: going there is offered.
    pub elsewhere: Option<PathBuf>,
    /// Changes of it are put aside.
    pub has_stash: bool,
}

/// All branches.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BranchList {
    /// The one everything goes into: a pull request, "Update from main".
    pub default: Option<BranchRow>,
    /// Those used last, the newest first.
    pub recent: Vec<BranchRow>,
    /// All others, by name; then those that are only at a remote.
    pub other: Vec<BranchRow>,
}

/// The default branch: that of the remote, if it is known, as it stands here or else there. If not, `main` or `master`.
pub(crate) fn default_of<'a>(refs: &'a Refs, remote: Option<&RemoteName>) -> Option<&'a Branch> {
    let named = |name: &RefName| refs.branches.iter().find(|branch| branch.reference == *name);
    let there = remote.and_then(|remote| refs.defaults.iter().find_map(|name| name.branch_at(remote).map(|branch| (name, branch))));
    if let Some((there, name)) = there {
        return named(&name.to_ref()).or_else(|| named(there));
    }
    ["main", "master"].iter().filter_map(|name| BranchName::new(*name).ok()).find_map(|name| named(&name.to_ref()))
}

/// All branches as they stood at one moment: [`Repo::all_branches`](crate::Repo::all_branches). Typing in the field above the list asks nobody any more.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Branches(Arc<Rows>);

#[derive(Debug, PartialEq, Eq, Default)]
struct Rows {
    default: Option<BranchRow>,
    /// The newest first, all that are known.
    recent: Vec<BranchRow>,
    /// In the order of [`place`].
    other: Vec<BranchRow>,
}

/// By name, and those that are only at a remote at the end.
fn place(row: &BranchRow) -> (bool, String, RefName) {
    (row.local.is_none(), row.name.to_lowercase(), row.reference.clone())
}

impl Branches {
    pub(crate) fn new(
        refs: &Refs,
        head: &Head,
        remotes: &[RemoteName],
        default: Option<&Branch>,
        recent: &[BranchName],
        stashes: &[Stash],
    ) -> Self {
        let stashed: HashSet<&BranchName> = stashes
            .iter()
            .filter_map(|stash| match &stash.origin {
                StashOrigin::Ours(branch) => Some(branch),
                StashOrigin::Elsewhere => None,
            })
            .collect();
        let row = |branch: &Branch| {
            let local = branch.reference.branch();
            BranchRow {
                name: crate::command::short(&branch.reference),
                tip: branch.tip.clone(),
                committed: branch.committed,
                upstream: branch.upstream.clone(),
                is_current: local.is_some() && local.as_ref() == head.branch(),
                elsewhere: branch.elsewhere.clone(),
                has_stash: local.as_ref().is_some_and(|name| stashed.contains(name)),
                reference: branch.reference.clone(),
                local,
            }
        };
        // One at a remote that a branch here follows, or that has its name, is the same for a person.
        let here: HashSet<RefName> = refs
            .branches
            .iter()
            .filter(|branch| branch.reference.branch().is_some())
            .filter_map(|branch| branch.upstream.as_ref())
            .map(|upstream| upstream.branch.to_ref_at(&upstream.remote))
            .collect();
        let names: HashSet<BranchName> = refs.branches.iter().filter_map(|branch| branch.reference.branch()).collect();
        let is_double = |branch: &Branch| {
            branch.reference.branch().is_none()
                && (here.contains(&branch.reference)
                    || remotes.iter().filter_map(|remote| branch.reference.branch_at(remote)).any(|name| names.contains(&name)))
        };
        let mut rows: HashMap<&RefName, BranchRow> =
            refs.branches.iter().filter(|branch| !is_double(branch)).map(|branch| (&branch.reference, row(branch))).collect();
        let default = default.and_then(|branch| rows.remove(&branch.reference));
        let recent = recent.iter().filter_map(|name| rows.remove(&name.to_ref())).collect();
        let mut other: Vec<_> = rows.into_values().collect();
        other.sort_by_cached_key(place);
        Self(Arc::new(Rows { default, recent, other }))
    }

    /// Those with `text` in their names, large or small.
    #[must_use]
    pub fn matching(&self, text: &str) -> BranchList {
        let text = text.trim().to_lowercase();
        let shows = |row: &&BranchRow| text.is_empty() || row.name.to_lowercase().contains(&text);
        let mut used = self.0.recent.iter().filter(shows);
        let recent = used.by_ref().take(RECENT).cloned().collect();
        let mut other: Vec<_> = self.0.other.iter().filter(shows).cloned().collect();
        let in_order = other.len();
        other.extend(used.cloned());
        if other.len() > in_order {
            other.sort_by_cached_key(place);
        }
        BranchList { default: self.0.default.iter().find(shows).cloned(), recent, other }
    }

    fn rows(&self) -> impl Iterator<Item = &BranchRow> {
        self.0.default.iter().chain(&self.0.recent).chain(&self.0.other)
    }

    pub(crate) fn default_row(&self) -> Option<&BranchRow> {
        self.0.default.as_ref()
    }

    /// Changes of this branch are put aside.
    pub(crate) fn has_stash(&self, branch: Option<&BranchName>) -> bool {
        branch.is_some() && self.rows().any(|row| row.has_stash && row.local.as_ref() == branch)
    }

    /// There is one that is not checked out here.
    pub(crate) fn has_another(&self) -> bool {
        self.rows().any(|row| !row.is_current)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::time::UNIX_EPOCH;

    use super::*;

    fn branch(reference: &str, follows: Option<&str>) -> Branch {
        Branch {
            reference: RefName::new(reference).unwrap(),
            tip: ObjectId::parse(&"a".repeat(40)).unwrap(),
            committed: UNIX_EPOCH,
            summary: String::new(),
            upstream: follows.map(|name| Upstream {
                remote: RemoteName::origin(),
                branch: BranchName::new(name).unwrap(),
                exists: true,
                ahead: 0,
                behind: 0,
            }),
            elsewhere: None,
        }
    }

    fn refs() -> Refs {
        Refs {
            branches: vec![
                branch("refs/heads/trunk", Some("trunk")),
                branch("refs/heads/bow", Some("longer-bow")),
                branch("refs/heads/Anchor", None),
                branch("refs/heads/mast", None),
                branch("refs/remotes/origin/trunk", None),
                branch("refs/remotes/origin/longer-bow", None),
                branch("refs/remotes/origin/mast", None),
                branch("refs/remotes/origin/sail", None),
            ],
            defaults: vec![RefName::new("refs/remotes/origin/trunk").unwrap()],
            tags: Vec::new(),
        }
    }

    fn names(rows: &[BranchRow]) -> Vec<&str> {
        rows.iter().map(|row| row.name.as_str()).collect()
    }

    /// `trunk` is the default one, `bow` is checked out, `mast` has a stash.
    pub(crate) fn branches() -> Branches {
        let (refs, origin) = (refs(), RemoteName::origin());
        let name = |name: &str| BranchName::new(name).unwrap();
        let head = Head::Branch(name("bow"), ObjectId::parse(&"a".repeat(40)).unwrap());
        let recent = [name("trunk"), name("gone"), name("bow")];
        let stash = Stash {
            commit: ObjectId::parse(&"b".repeat(40)).unwrap(),
            origin: StashOrigin::Ours(name("mast")),
            made: UNIX_EPOCH,
            files: Vec::new(),
        };
        Branches::new(&refs, &head, std::slice::from_ref(&origin), default_of(&refs, Some(&origin)), &recent, &[stash])
    }

    fn list(text: &str) -> BranchList {
        branches().matching(text)
    }

    #[test]
    fn each_branch_stands_there_once() {
        let list = list("");
        assert_eq!(list.default.as_ref().unwrap().name, "trunk");
        assert_eq!(names(&list.recent), ["bow"], "the default one and one that is gone are left out");
        assert!(list.recent[0].is_current);
        assert_eq!(names(&list.other), ["Anchor", "mast", "origin/sail"]);
        assert!(list.other[1].has_stash && !list.other[0].has_stash);
    }

    #[test]
    fn the_filter_holds_for_all_parts() {
        let list = list("SA");
        assert!(list.default.is_none() && list.recent.is_empty());
        assert_eq!(names(&list.other), ["origin/sail"]);
    }

    /// Only five stand under "Recent branches"; the others are not lost for that.
    #[test]
    fn what_has_no_place_among_the_recent_ones_stands_by_its_name() {
        let all: Vec<_> = ["a", "b", "c", "d", "e", "f", "g"].into_iter().map(|name| BranchName::new(name).unwrap()).collect();
        let branches = all.iter().map(|name| branch(&name.to_ref().to_string(), None)).collect();
        let refs = Refs { branches, ..Refs::default() };
        let recent: Vec<_> = all.iter().skip(1).rev().cloned().collect();
        let head = Head::Unborn(BranchName::new("main").unwrap());
        let list = Branches::new(&refs, &head, &[], None, &recent, &[]).matching("");
        assert_eq!(names(&list.recent), ["g", "f", "e", "d", "c"]);
        assert_eq!(names(&list.other), ["a", "b"]);
    }

    #[test]
    fn without_a_remote_the_usual_names_count() {
        let refs = Refs { branches: vec![branch("refs/heads/x", None), branch("refs/heads/master", None)], ..Refs::default() };
        assert_eq!(default_of(&refs, None).unwrap().reference.to_string(), "refs/heads/master");
        assert!(default_of(&Refs::default(), None).is_none());
    }
}
