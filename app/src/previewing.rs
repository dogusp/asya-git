//! What a pull request would have in it, before it is begun (docs/DESIGN.md §5): the branch it goes into, and what its merge would come to. The service
//! merges this branch into the other one, so the core's look ahead is read from the other side: what is only here is what comes in.

use asya_for_git_core::{Ahead, BranchRow, MergePreview};
use asya_for_git_model::{BranchName, RemoteName, RepoPath, Revision};

use crate::{at_service, doing};

/// The branch it goes into.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Base {
    /// For people.
    pub(crate) name: String,
    /// What it is compared with: the branch as the remote had it last, since it is merged there and not here.
    pub(crate) compared: Revision,
    /// What the service calls it. None if it is only on this computer.
    pub(crate) there: Option<BranchName>,
}

pub(crate) fn base(row: &BranchRow, all: &[BranchRow], remotes: &[RemoteName]) -> Base {
    if let Some(upstream) = row.upstream.as_ref().filter(|upstream| upstream.exists) {
        let compared = Revision::Ref(upstream.branch.to_ref_at(&upstream.remote));
        return Base { name: row.name.clone(), compared, there: Some(upstream.branch.clone()) };
    }
    let Some(local) = &row.local else {
        return Base { name: row.name.clone(), compared: Revision::Ref(row.reference.clone()), there: at_service::target(row) };
    };
    // It follows nothing, but a remote can have one of its name all the same.
    let at_remote = |other: &&BranchRow| remotes.iter().any(|remote| other.reference.branch_at(remote).as_ref() == Some(local));
    let there = all.iter().find(at_remote);
    Base { name: row.name.clone(), compared: Revision::Ref(there.unwrap_or(row).reference.clone()), there: there.map(|_| local.clone()) }
}

/// The branch to begin with: that of the pull request that is there already, or the default one.
pub(crate) fn first<'a>(all: &'a [BranchRow], default: Option<&'a BranchRow>, of_request: Option<&BranchName>) -> Option<&'a BranchRow> {
    let wanted = |row: &&BranchRow| of_request.is_some() && at_service::target(row).as_ref() == of_request;
    all.iter().find(wanted).or(default)
}

/// What the merge would come to.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Outcome {
    pub(crate) words: String,
    pub(crate) warns: bool,
    /// There is something to merge.
    pub(crate) can: bool,
    /// The files that need a decision.
    pub(crate) conflicts: Vec<RepoPath>,
}

pub(crate) fn outcome(ahead: &Ahead, base: &str) -> Outcome {
    let stop = |words: String, warns| Outcome { words, warns, ..Outcome::default() };
    match &ahead.preview {
        MergePreview::Unrelated => stop(format!("It has no commit in common with {base}, so it can't be merged."), true),
        _ if ahead.ahead == 0 => stop(format!("There is nothing to merge: {base} has all of it already."), false),
        MergePreview::Clean(_) => Outcome { words: "It can be merged without conflicts.".into(), can: true, ..Outcome::default() },
        MergePreview::Conflicts { files, .. } => {
            let what = match files.len() {
                0 => "It conflicts".to_owned(),
                1 => "1 file conflicts".to_owned(),
                number => format!("{} conflict", doing::files(number)),
            };
            Outcome {
                words: format!("{what} with {base}. This can be solved later too."),
                warns: true,
                can: true,
                conflicts: files.clone(),
            }
        }
    }
}

/// "3 commits · 4 files".
pub(crate) fn counts(ahead: &Ahead, files: usize) -> String {
    format!("{} · {}", doing::commits(ahead.ahead as usize), doing::files(files))
}

/// What its button says. `first`: what has to be sent before the service can show anything.
pub(crate) fn action(has_request: bool, first: Option<&str>, service: Option<&str>) -> String {
    let verb = match (has_request, first) {
        (true, _) => "Show it".to_owned(),
        (false, Some(first)) => format!("{first} and create it"),
        (false, None) => "Create it".to_owned(),
    };
    service.map_or_else(|| verb.clone(), |service| format!("{verb} at {service}"))
}

/// Why its button can't be pressed. `why_not` is the core's word about pull requests here. One that is there already can always be shown.
pub(crate) fn hindered(why_not: Option<&str>, has_request: bool, outcome: &Outcome, base: &Base) -> Option<String> {
    if let Some(reason) = why_not {
        Some(reason.to_owned())
    } else if has_request {
        None
    } else if !outcome.can {
        Some("There is nothing to merge".to_owned())
    } else if base.there.is_none() {
        Some(format!("{} is only on this computer", base.name))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use asya_for_git_model::{ObjectId, RefName, Upstream};

    use super::*;

    fn id() -> ObjectId {
        ObjectId::parse(&"a".repeat(40)).unwrap()
    }

    fn row(reference: &str, name: &str, is_local: bool, upstream: Option<&str>) -> BranchRow {
        let branch = |name: &str| BranchName::new(name).unwrap();
        BranchRow {
            reference: RefName::new(reference).unwrap(),
            name: name.into(),
            local: is_local.then(|| branch(name)),
            tip: id(),
            committed: SystemTime::UNIX_EPOCH,
            upstream: upstream.map(|name| Upstream {
                remote: RemoteName::origin(),
                branch: branch(name),
                exists: true,
                ahead: 0,
                behind: 0,
            }),
            is_current: false,
            elsewhere: None,
            has_stash: false,
        }
    }

    fn compared(base: &Base) -> String {
        match &base.compared {
            Revision::Ref(name) => name.to_string(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn it_is_compared_with_what_the_remote_has() {
        let remotes = [RemoteName::origin()];
        let all = [
            row("refs/heads/trunk", "trunk", true, Some("main")),
            row("refs/heads/quay", "quay", true, None),
            row("refs/remotes/origin/quay", "origin/quay", false, None),
            row("refs/heads/mine", "mine", true, None),
        ];
        let seen = |place: usize| {
            let base = base(&all[place], &all, &remotes);
            (compared(&base), base.there.map(|name| name.to_string()))
        };
        assert_eq!(seen(0), ("refs/remotes/origin/main".into(), Some("main".into())));
        assert_eq!(seen(1), ("refs/remotes/origin/quay".into(), Some("quay".into())));
        assert_eq!(seen(2), ("refs/remotes/origin/quay".into(), Some("quay".into())));
        assert_eq!(seen(3), ("refs/heads/mine".into(), None), "only here");
    }

    #[test]
    fn it_begins_with_the_base_of_the_request_that_is_there() {
        let all =
            [row("refs/heads/main", "main", true, Some("main")), row("refs/remotes/origin/release/2", "origin/release/2", false, None)];
        let name = |of: Option<&str>| {
            let of = of.map(|name| BranchName::new(name).unwrap());
            first(&all, Some(&all[0]), of.as_ref()).unwrap().name.clone()
        };
        assert_eq!([name(None), name(Some("release/2")), name(Some("gone"))], ["main", "origin/release/2", "main"]);
        assert!(first(&all, None, None).is_none());
    }

    #[test]
    fn it_says_what_the_merge_comes_to() {
        let ahead = |ahead, preview| Ahead { ahead, behind: 2, preview, in_the_way: Vec::new() };
        let clean = outcome(&ahead(3, MergePreview::Clean(id())), "main");
        assert!(clean.can && !clean.warns && clean.words == "It can be merged without conflicts.");
        let files = vec![RepoPath::new("hull.rs").unwrap()];
        let conflicts = outcome(&ahead(3, MergePreview::Conflicts { tree: id(), files: files.clone() }), "main");
        assert!(conflicts.can && conflicts.warns && conflicts.conflicts == files);
        assert_eq!(conflicts.words, "1 file conflicts with main. This can be solved later too.");
        let none = outcome(&ahead(0, MergePreview::Clean(id())), "main");
        assert!(!none.can && !none.warns && none.words.contains("nothing to merge"));
        let apart = outcome(&ahead(3, MergePreview::Unrelated), "main");
        assert!(!apart.can && apart.warns);
    }

    #[test]
    fn its_button_says_what_is_sent_first() {
        assert_eq!(action(false, Some("Push"), Some("GitHub")), "Push and create it at GitHub");
        assert_eq!(action(false, Some("Publish"), Some("GitLab")), "Publish and create it at GitLab");
        assert_eq!(action(true, Some("Push"), Some("GitHub")), "Show it at GitHub", "nothing is sent for one that is there");
        assert_eq!(action(false, None, None), "Create it");
    }

    #[test]
    fn its_button_says_why_it_is_off() {
        let base = |there: Option<&str>| Base {
            name: "quay".into(),
            compared: Revision::Head,
            there: there.map(|name| BranchName::new(name).unwrap()),
        };
        let can = Outcome { can: true, ..Outcome::default() };
        assert_eq!(hindered(None, false, &can, &base(Some("quay"))), None);
        assert_eq!(
            hindered(Some("Nobody is signed in at its service"), true, &can, &base(Some("quay"))).unwrap(),
            "Nobody is signed in at its service"
        );
        assert_eq!(hindered(None, false, &can, &base(None)).unwrap(), "quay is only on this computer");
        assert!(hindered(None, false, &Outcome::default(), &base(Some("quay"))).is_some());
        assert_eq!(hindered(None, true, &Outcome::default(), &base(None)), None, "it can be shown");
    }
}
