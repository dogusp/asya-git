//! The list of repositories: recent ones, then all by service and owner (docs/DESIGN.md §4).

use std::{cmp::Reverse, collections::HashMap, path::PathBuf};

use asya_for_git_model::{RemoteAddress, RepositoryId};
use asya_for_git_store::SavedRepository;

/// So many stand under "Recent", and only if there are more than that at all.
const RECENT: usize = 3;

/// The marks beside a repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Marks {
    /// Files have changes.
    pub has_changes: bool,
    /// Commits to push.
    pub ahead: u32,
    /// Commits to pull.
    pub behind: u32,
}

/// What was seen of a repository since the app started.
#[derive(Debug, Clone, Default)]
pub(crate) struct Facts {
    pub(crate) remote: Option<RemoteAddress>,
    pub(crate) marks: Option<Marks>,
}

/// A repository in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryRow {
    /// What it is known by.
    pub id: RepositoryId,
    /// The name the user gave it, or that of its folder.
    pub name: String,
    /// Its folder.
    pub folder: PathBuf,
    /// Its folder is gone: find it, clone it again or remove it.
    pub is_missing: bool,
    /// Where it can be cloned from again, if that is known.
    pub remote: Option<RemoteAddress>,
    /// Its marks. None while nobody has looked, or if the setting is off.
    pub marks: Option<Marks>,
}

/// Repositories under one heading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryGroup {
    /// The heading: "Recent", `github.com/harbour-team`, or "On this computer".
    pub title: String,
    /// The repositories.
    pub rows: Vec<RepositoryRow>,
}

/// Groups those that have `text` in their name, alias or owner. With a text there is no "Recent": each stands there once.
pub(crate) fn grouped(
    repositories: &[SavedRepository],
    facts: &HashMap<RepositoryId, Facts>,
    text: &str,
    with_marks: bool,
) -> Vec<RepositoryGroup> {
    let text = text.trim().to_lowercase();
    let row = |saved: &SavedRepository| {
        let facts = facts.get(&saved.id());
        RepositoryRow {
            id: saved.id(),
            name: name(saved),
            folder: saved.folder.clone(),
            is_missing: saved.missing,
            // What was seen last time counts until it was looked at.
            remote: facts.map_or_else(|| saved.remote.clone(), |facts| facts.remote.clone()),
            marks: facts.and_then(|facts| facts.marks).filter(|_| with_marks && !saved.missing),
        }
    };
    let mut groups: Vec<RepositoryGroup> = Vec::new();
    for saved in repositories {
        let row = row(saved);
        let title = row.remote.as_ref().and_then(owner).unwrap_or_else(|| "On this computer".to_owned());
        if !text.is_empty() && !row.name.to_lowercase().contains(&text) && !title.to_lowercase().contains(&text) {
            continue;
        }
        match groups.iter_mut().find(|group| group.title == title) {
            Some(group) => group.rows.push(row),
            None => groups.push(RepositoryGroup { title, rows: vec![row] }),
        }
    }
    for group in &mut groups {
        group.rows.sort_by_cached_key(|row| (row.name.to_lowercase(), row.id));
    }
    groups.sort_by_cached_key(|group| (group.title == "On this computer", group.title.to_lowercase()));
    if text.is_empty() && repositories.len() > RECENT {
        let mut recent: Vec<_> = repositories.iter().filter(|saved| saved.opened.is_some()).collect();
        recent.sort_by_key(|saved| Reverse(saved.opened));
        let rows: Vec<_> = recent.into_iter().take(RECENT).map(row).collect();
        if !rows.is_empty() {
            groups.insert(0, RepositoryGroup { title: "Recent".to_owned(), rows });
        }
    }
    groups
}

/// The name a repository has in this app.
pub(crate) fn name(saved: &SavedRepository) -> String {
    let of_folder = || saved.folder.file_name().unwrap_or(saved.folder.as_os_str()).to_string_lossy().into_owned();
    saved.alias.clone().filter(|alias| !alias.is_empty()).unwrap_or_else(of_folder)
}

/// Host and owner, with every group.
fn owner(address: &RemoteAddress) -> Option<String> {
    let mut parts = address.repository();
    parts.pop()?;
    let host = address.host()?;
    Some(if parts.is_empty() { host.to_owned() } else { format!("{host}/{}", parts.join("/")) })
}

#[cfg(test)]
mod tests {
    use std::{path::Path, time::Duration};

    use asya_for_git_store::{Moment, State};

    use super::*;

    fn state(names: &[&str]) -> State {
        let mut state = State::default();
        let now = Moment::now();
        for (number, name) in names.iter().enumerate() {
            let id = state.add_repository(&Path::new("/boats").join(name));
            let later = now.time() + Duration::from_secs(number as u64);
            let moment = serde_json::to_value(later.duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()).unwrap();
            state.open_repository(id, serde_json::from_value(moment).unwrap());
        }
        state
    }

    fn titles(groups: &[RepositoryGroup]) -> Vec<(&str, Vec<&str>)> {
        groups.iter().map(|group| (group.title.as_str(), group.rows.iter().map(|row| row.name.as_str()).collect())).collect()
    }

    #[test]
    fn they_stand_by_service_and_owner() {
        let state = state(&["lamp", "Bow", "anchor", "mast"]);
        let mut facts = HashMap::new();
        for (saved, address) in state.repositories().iter().zip(["git@github.com:harbour/lamp.git", "https://gitlab.com/a/b/bow"]) {
            facts.insert(saved.id(), Facts { remote: Some(RemoteAddress::parse(address).unwrap()), marks: None });
        }
        let groups = grouped(state.repositories(), &facts, "", true);
        let expected: Vec<(&str, Vec<&str>)> = vec![
            ("Recent", vec!["mast", "anchor", "Bow"]),
            ("github.com/harbour", vec!["lamp"]),
            ("gitlab.com/a/b", vec!["Bow"]),
            ("On this computer", vec!["anchor", "mast"]),
        ];
        assert_eq!(titles(&groups), expected);
        assert_eq!(titles(&grouped(state.repositories(), &facts, "HARBOUR", true)), [("github.com/harbour", vec!["lamp"])]);
    }

    #[test]
    fn few_have_no_recent_ones_and_an_alias_counts() {
        let mut state = state(&["lamp"]);
        let id = state.repositories()[0].id();
        state.repository_mut(id).unwrap().alias = Some("Lighthouse".into());
        let facts = HashMap::from([(id, Facts { remote: None, marks: Some(Marks { has_changes: true, ahead: 1, behind: 0 }) })]);
        let groups = grouped(state.repositories(), &facts, "", false);
        assert_eq!(titles(&groups), [("On this computer", vec!["Lighthouse"])]);
        assert_eq!(groups[0].rows[0].marks, None, "the setting is off");
        assert!(grouped(state.repositories(), &facts, "", true)[0].rows[0].marks.is_some());
    }
}
