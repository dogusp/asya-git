//! The list of repositories as the foldout of the toolbar shows it, and what can be done with one of them without opening it.

use std::{path::PathBuf, sync::Arc};

use asya_for_git_core::{Marks, RepositoryGroup, RepositoryRow};
use asya_for_git_model::{Failure, FailureKind, RepositoryId};

use crate::{
    desk,
    notices::{self, Act, Banner, Kind},
    open, rows, running,
    system::TRASH,
};

/// A row: a repository under one of the headings. One that was open lately stands there twice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Row {
    /// The heading.
    pub(crate) group: String,
    /// It.
    pub(crate) repository: RepositoryRow,
    /// It is the one that is open.
    pub(crate) is_open: bool,
}

impl rows::Row for Row {
    type Key = (String, u64);

    fn key(&self) -> Self::Key {
        (self.group.clone(), self.repository.id.0)
    }
}

/// The rows of all groups, one below the other.
pub(crate) fn rows(groups: Vec<RepositoryGroup>, open: Option<RepositoryId>) -> Vec<Row> {
    let of_group = |RepositoryGroup { title, rows }: RepositoryGroup| {
        rows.into_iter().map(move |repository| Row { group: title.clone(), is_open: open == Some(repository.id), repository })
    };
    groups.into_iter().flat_map(of_group).collect()
}

/// Where the keyboard starts: on the one that is open, or on the first.
pub(crate) fn first(rows: &[Row]) -> Option<usize> {
    rows.iter().position(|row| row.is_open).or_else(|| (!rows.is_empty()).then_some(0))
}

/// How many there are, for a screen reader: "3 repositories". Each counts once.
pub(crate) fn found(rows: &[Row]) -> String {
    let ids: std::collections::HashSet<_> = rows.iter().map(|row| row.repository.id).collect();
    match ids.len() {
        0 => "No repositories".to_owned(),
        1 => "1 repository".to_owned(),
        number => format!("{number} repositories"),
    }
}

impl Row {
    /// What a screen reader says of it: the name, and everything that its marks show.
    pub(crate) fn spoken(&self) -> String {
        let Marks { has_changes, ahead, behind } = self.repository.marks.unwrap_or_default();
        let commits = |number: u32| if number == 1 { "1 commit".to_owned() } else { format!("{number} commits") };
        let parts = [
            self.is_open.then(|| "open now".to_owned()),
            self.repository.is_missing.then(|| "its folder is missing".to_owned()),
            has_changes.then(|| "has changes".to_owned()),
            (ahead > 0).then(|| format!("{} to push", commits(ahead))),
            (behind > 0).then(|| format!("{} to pull", commits(behind))),
        ];
        std::iter::once(self.repository.name.clone()).chain(parts.into_iter().flatten()).collect::<Vec<_>>().join(", ")
    }
}

/// The repository that QML names.
pub(crate) fn id(key: &str) -> Option<RepositoryId> {
    key.parse().ok().map(RepositoryId)
}

/// The name of a repository in the list. Empty if it is not there.
pub(crate) fn name(id: RepositoryId) -> String {
    let state = desk::state();
    let Some(saved) = state.repository(id) else { return String::new() };
    let of_folder = || saved.folder.file_name().unwrap_or(saved.folder.as_os_str()).to_string_lossy().into_owned();
    saved.alias.clone().filter(|alias| !alias.is_empty()).unwrap_or_else(of_folder)
}

/// Its folder.
pub(crate) fn folder(id: RepositoryId) -> Option<PathBuf> {
    desk::state().repository(id).map(|saved| saved.folder.clone())
}

/// From where it can be cloned again. Empty if nobody knows.
pub(crate) fn address(id: RepositoryId) -> String {
    let groups = open::core().map(|core| core.repositories("")).unwrap_or_default();
    let row = groups.into_iter().flat_map(|group| group.rows).find(|row| row.id == id);
    row.and_then(|row| row.remote).map(|remote| remote.to_string()).unwrap_or_default()
}

/// Why it has no page at a service. Empty if it can have one.
pub(crate) fn why_no_page(id: RepositoryId) -> &'static str {
    open::core().and_then(|core| core.why_no_page(id)).unwrap_or_default()
}

/// Removes it from the list, after a question if the settings want one.
pub(crate) fn remove_asking(id: RepositoryId) {
    if desk::settings().prompts.remove_repository {
        open::want("remove-repository", id.0.to_string());
    } else {
        remove(id);
    }
}

/// Takes it from the list. Its folder stays, and so the way back is to add it again.
pub(crate) fn remove(id: RepositoryId) {
    let (name, Some(folder)) = (name(id), folder(id)) else { return };
    notices::action_begins();
    open::remove(id);
    let back: Act = Arc::new(move || open::add(folder.clone()));
    notices::show(
        Banner::new(Kind::Done, format!("{name} is not in the list any more. Its folder is still there.")).with_action("Undo", back),
    );
}

/// Moves its folder to the trash and takes it from the list.
pub(crate) fn trash(id: RepositoryId) {
    let Some(core) = open::core() else { return };
    let name = name(id);
    notices::action_begins();
    let running = running::begin(format!("Moving {name} to the {TRASH}"));
    desk::spawn(async move {
        match core.trash_folder(id).await {
            Ok(()) => {
                open::close_if(id);
                notices::show(Banner::new(Kind::Done, format!("The folder of {name} is in the {TRASH}.")));
            }
            // If it is open it stays so: the core follows it again.
            Err(failure) => {
                notices::failed(&format!("The folder was not moved to the {TRASH}. The repository is still in the list."), &failure, &[]);
            }
        }
        drop(running);
    });
}

/// What another program of the user shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outside {
    Editor,
    Terminal,
    Files,
}

/// Opens the folder of a repository in another program. Of the open one it is that of its worktree.
pub(crate) fn show_outside(id: RepositoryId, program: Outside) {
    let Some(core) = open::core() else { return };
    let of_open = open::repo().filter(|repo| repo.id() == id).map(|repo| repo.folder());
    let Some(folder) = of_open.or_else(|| folder(id)) else { return };
    desk::spawn(async move {
        let (answer, title) = match program {
            Outside::Editor => (core.open_in_editor(&folder, None).await, "The editor could not be opened."),
            Outside::Terminal => (core.open_in_terminal(&folder).await, "The terminal could not be opened."),
            Outside::Files => (core.open_folder(&folder, None).await, "The folder could not be shown."),
        };
        if let Err(failure) = answer {
            tell_program(title, &failure);
        }
    });
}

/// Opens a folder in the editor with this name, whatever the settings say.
pub(crate) fn open_with(folder: PathBuf, editor: String) {
    let Some(core) = open::core() else { return };
    desk::spawn(async move {
        if let Err(failure) = core.open_in_editor(&folder, Some(&editor)).await {
            tell_program(&format!("{editor} could not be opened."), &failure);
        }
    });
}

/// The sentence of another program's failure is in its details.
fn tell_program(title: &str, failure: &Failure) {
    if failure.kind == FailureKind::Unknown && !failure.details.is_empty() {
        notices::trouble(title, &crate::signing::sentence(failure));
    } else {
        notices::failed(title, failure, &[]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repository(id: u64, name: &str) -> RepositoryRow {
        RepositoryRow {
            id: RepositoryId(id),
            name: name.into(),
            folder: PathBuf::from("/boats").join(name),
            is_missing: false,
            remote: None,
            marks: None,
        }
    }

    fn groups() -> Vec<RepositoryGroup> {
        vec![
            RepositoryGroup { title: "Recent".into(), rows: vec![repository(2, "bow")] },
            RepositoryGroup { title: "On this computer".into(), rows: vec![repository(1, "anchor"), repository(2, "bow")] },
        ]
    }

    #[test]
    fn one_that_stands_twice_has_two_keys_and_counts_once() {
        let rows = rows(groups(), Some(RepositoryId(2)));
        let keys: std::collections::HashSet<_> = rows.iter().map(rows::Row::key).collect();
        assert_eq!((rows.len(), keys.len(), found(&rows).as_str()), (3, 3, "2 repositories"));
        assert_eq!(rows.iter().map(|row| row.is_open).collect::<Vec<_>>(), [true, false, true]);
    }

    #[test]
    fn the_keyboard_starts_on_the_open_one() {
        assert_eq!(first(&rows(groups(), Some(RepositoryId(1)))), Some(1));
        assert_eq!(first(&rows(groups(), None)), Some(0));
        assert_eq!(first(&[]), None);
        assert_eq!(found(&[]), "No repositories");
    }

    #[test]
    fn a_screen_reader_hears_every_mark() {
        let marks = Some(Marks { has_changes: true, ahead: 1, behind: 3 });
        let row = Row { group: String::new(), repository: RepositoryRow { marks, ..repository(1, "lamp") }, is_open: true };
        assert_eq!(row.spoken(), "lamp, open now, has changes, 1 commit to push, 3 commits to pull");
        let gone = Row { repository: RepositoryRow { is_missing: true, ..repository(1, "lamp") }, is_open: false, ..row };
        assert_eq!(gone.spoken(), "lamp, its folder is missing");
    }

    #[test]
    fn only_a_number_names_a_repository() {
        assert_eq!((id("12"), id(""), id("-1"), id("lamp")), (Some(RepositoryId(12)), None, None, None));
    }
}
