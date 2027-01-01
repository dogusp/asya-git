//! The branches as the foldout shows them: the default one, recent ones, all others.

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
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

/// Those with `text` in their names.
pub(crate) fn listed(
    refs: &Refs,
    head: &Head,
    remotes: &[RemoteName],
    default: Option<&Branch>,
    recent: &[BranchName],
    stashes: &[Stash],
    text: &str,
) -> BranchList {
    let text = text.trim().to_lowercase();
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
    let shows = |row: &BranchRow| text.is_empty() || row.name.to_lowercase().contains(&text);
    let rows: HashMap<&RefName, BranchRow> =
        refs.branches.iter().filter(|branch| !is_double(branch)).map(|branch| (&branch.reference, row(branch))).collect();

    let default = default.map(|branch| &branch.reference);
    let mut list =
        BranchList { default: default.and_then(|name| rows.get(name)).filter(|row| shows(row)).cloned(), ..BranchList::default() };
    let mut taken: HashSet<RefName> = default.into_iter().cloned().collect();
    for name in recent.iter().map(BranchName::to_ref) {
        if list.recent.len() == RECENT {
            break;
        }
        if let Some(row) = rows.get(&name).filter(|row| shows(row))
            && taken.insert(name)
        {
            list.recent.push(row.clone());
        }
    }
    list.other = rows.into_values().filter(|row| !taken.contains(&row.reference) && shows(row)).collect();
    list.other.sort_by_cached_key(|row| (row.local.is_none(), row.name.to_lowercase(), row.reference.clone()));
    list
}

#[cfg(test)]
mod tests {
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

    fn list(text: &str) -> BranchList {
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
        listed(&refs, &head, std::slice::from_ref(&origin), default_of(&refs, Some(&origin)), &recent, &[stash], text)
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

    #[test]
    fn without_a_remote_the_usual_names_count() {
        let refs = Refs { branches: vec![branch("refs/heads/x", None), branch("refs/heads/master", None)], ..Refs::default() };
        assert_eq!(default_of(&refs, None).unwrap().reference.to_string(), "refs/heads/master");
        assert!(default_of(&Refs::default(), None).is_none());
    }
}
