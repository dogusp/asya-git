//! The list of changed files (docs/DESIGN.md §3, "Changes"): which rows are selected, what is said of them, and what is done with them. What goes into
//! the commit is the core's; what is selected is only looked at, and what the menu is about.

use std::{collections::HashSet, path::PathBuf};

use asya_for_git_core::{ChangeRow, Command, DiffView, Ignored, Repo, Tick};
use asya_for_git_model::{ChangeKind, RepoPath};

use crate::{
    commands::{CommandId, Handler, Table},
    desk,
    doing::{self, files},
    notices, open,
    questions::{self, Question},
    rows,
};

/// A row of the list.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Row {
    pub(crate) change: ChangeRow,
    pub(crate) is_selected: bool,
}

impl rows::Row for Row {
    type Key = RepoPath;

    fn key(&self) -> RepoPath {
        self.change.path.clone()
    }
}

/// How a row is chosen: `ListPane.Choice`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Choice {
    Only,
    Toggle,
    Range,
}

impl Choice {
    pub(crate) const fn numbered(number: i32) -> Self {
        match number {
            1 => Self::Toggle,
            2 => Self::Range,
            _ => Self::Only,
        }
    }
}

/// The selected rows.
#[derive(Debug, Clone, Default)]
pub(crate) struct Selected {
    files: HashSet<RepoPath>,
    /// Where a range begins.
    from: Option<RepoPath>,
    /// The place of the last choice, for when that row goes.
    place: usize,
}

impl Selected {
    pub(crate) fn has(&self, path: &RepoPath) -> bool {
        self.files.contains(path)
    }

    pub(crate) fn choose(&mut self, all: &[RepoPath], row: usize, choice: Choice) {
        let Some(path) = all.get(row) else { return };
        self.place = row;
        match choice {
            Choice::Only => self.files = HashSet::from([path.clone()]),
            Choice::Toggle => {
                if !self.files.remove(path) {
                    self.files.insert(path.clone());
                }
            }
            Choice::Range => {
                let from = self.from.as_ref().and_then(|from| all.iter().position(|path| path == from)).unwrap_or(row);
                self.files = all[from.min(row)..=from.max(row)].iter().cloned().collect();
                return;
            }
        }
        self.from = Some(path.clone());
    }

    pub(crate) fn choose_all(&mut self, all: &[RepoPath]) {
        self.files = all.iter().cloned().collect();
    }

    /// The list is this now. What is gone is not selected any more, and if nothing is left, the row that came into its place is: after a commit or a
    /// discard the next file is looked at.
    pub(crate) fn keep(&mut self, all: &[RepoPath]) {
        let there: HashSet<_> = all.iter().collect();
        self.files.retain(|path| there.contains(path));
        if self.files.is_empty() && !all.is_empty() {
            self.choose(all, self.place.min(all.len() - 1), Choice::Only);
        }
    }

    /// The only one, whose diff is shown.
    pub(crate) fn only<'a>(&self, all: &'a [RepoPath]) -> Option<&'a RepoPath> {
        if self.files.len() == 1 { all.iter().find(|path| self.has(path)) } else { None }
    }
}

/// The name that `StateMark` has for what happened to a file.
pub(crate) const fn state(change: &ChangeRow) -> &'static str {
    if change.conflict.is_some() {
        return "conflicted";
    }
    match change.kind {
        ChangeKind::Added | ChangeKind::Copied => "added",
        ChangeKind::Deleted => "deleted",
        ChangeKind::Renamed => "renamed",
        ChangeKind::Conflicted => "conflicted",
        ChangeKind::Modified | ChangeKind::TypeChanged => "modified",
    }
}

/// What a check box says of itself.
const fn tick(tick: Tick) -> &'static str {
    match tick {
        Tick::All => "included",
        Tick::Some => "partly included",
        Tick::Nothing => "not included",
    }
}

/// What a screen reader says of a row.
pub(crate) fn spoken(change: &ChangeRow) -> String {
    let mut words = vec![format!("{}{}", change.folder, change.name), state(change).to_owned()];
    words.extend(change.from.as_ref().map(|from| format!("before: {from}")));
    words.extend(submodule(change));
    words.push(tick(change.tick).to_owned());
    words.join(", ")
}

/// What differs in a submodule. Its own files can't be committed from here.
pub(crate) fn submodule(change: &ChangeRow) -> Option<String> {
    let state = change.submodule?;
    let parts = [(state.commit, "another commit"), (state.changes, "changed files"), (state.untracked, "new files")];
    let parts: Vec<_> = parts.into_iter().filter_map(|(is_so, words)| is_so.then_some(words)).collect();
    Some(format!("submodule with {}", if parts.is_empty() { "changes".to_owned() } else { parts.join(" and ") }))
}

/// The line over the list: "3 files", or with a filter "1 of 3 files".
pub(crate) fn found(shown: usize, all: usize, is_cut_off: bool) -> String {
    let count = if shown == all { files(all) } else { format!("{shown} of {}", files(all)) };
    if is_cut_off { format!("{count}. More changed than can be listed; those are in no commit.") } else { count }
}

/// The folder of a path as a path. None at the root.
pub(crate) fn folder(path: &RepoPath) -> Option<RepoPath> {
    let bytes = path.as_bytes();
    let end = bytes.iter().rposition(|byte| *byte == b'/')?;
    RepoPath::new(&bytes[..end]).ok()
}

/// What of these files is ignored from now on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ignore {
    Files,
    Folder,
    Ending,
}

pub(crate) fn ignored(paths: &[RepoPath], what: Ignore) -> Vec<Ignored> {
    match what {
        Ignore::Files => paths.iter().cloned().map(Ignored::File).collect(),
        Ignore::Folder => paths.first().and_then(folder).map(Ignored::Folder).into_iter().collect(),
        Ignore::Ending => paths.first().and_then(RepoPath::extension).map(Ignored::Ending).into_iter().collect(),
    }
}

/// Discards the changes of these files, after the question if the settings want it.
pub(crate) fn discard(repo: Repo, paths: Vec<RepoPath>) {
    if paths.is_empty() {
        return;
    }
    let command = Command::Discard(paths.clone());
    if !desk::settings().prompts.discard_changes {
        doing::run_in(repo, command);
        return;
    }
    notices::action_begins();
    let id = repo.id();
    let (title, text) = discard_words(&paths);
    questions::ask(
        Question::new(title, text)
            .about(paths.iter().map(ToString::to_string))
            .deleting("Discard", move || doing::run_in(repo.clone(), command.clone()))
            .with_never_again(|settings| settings.prompts.discard_changes = false)
            .of(id),
    );
}

/// Discards changed lines of the diff that is shown, after the question if the settings want it.
pub(crate) fn discard_lines(repo: Repo, view: &DiffView, picked: Vec<(usize, Vec<usize>)>) {
    let lines = by_hunk(repo.chosen_lines(view).len(), picked);
    let count: usize = lines.iter().map(Vec::len).sum();
    if count == 0 {
        return;
    }
    let (command, name) = (view.discard(lines), view.file().path.file_name());
    if !desk::settings().prompts.discard_changes {
        doing::run_in(repo, command);
        return;
    }
    notices::action_begins();
    let id = repo.id();
    let what = if count == 1 { "1 changed line".to_owned() } else { format!("{count} changed lines") };
    questions::ask(
        Question::new(
            format!("Discard {what} of {name}?"),
            "The file as it is now goes to the trash first. Where there is none, you are asked again before anything is lost.",
        )
        .deleting("Discard", move || doing::run_in(repo.clone(), command.clone()))
        .with_never_again(|settings| settings.prompts.discard_changes = false)
        .of(id),
    );
}

/// The places of the lines for each hunk of a diff with so many, in order.
fn by_hunk(hunks: usize, picked: Vec<(usize, Vec<usize>)>) -> Vec<Vec<usize>> {
    let most = picked.iter().map(|(hunk, _)| hunk + 1).max().unwrap_or_default();
    let mut all = vec![Vec::new(); hunks.max(most)];
    for (hunk, lines) in picked {
        all[hunk].extend(lines);
    }
    for lines in &mut all {
        lines.sort_unstable();
        lines.dedup();
    }
    all
}

fn discard_words(paths: &[RepoPath]) -> (String, String) {
    let title = match paths {
        [one] => format!("Discard the changes of {}?", one.file_name()),
        more => format!("Discard the changes of {}?", files(more.len())),
    };
    (title, "They go to the trash. Where there is none, you are asked again before anything is lost.".into())
}

/// Opens a file in another program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outside {
    Editor,
    Usual,
    Folder,
}

pub(crate) fn open_outside(repo: &Repo, path: &RepoPath, program: Outside) {
    let (Some(core), Some(path)) = (open::core(), repo.path_of(path)) else { return };
    desk::spawn(async move {
        let path: PathBuf = path;
        let (answer, title) = match program {
            Outside::Editor => (core.open_in_editor(&path, None).await, "The editor could not be opened."),
            Outside::Folder => (core.show_in_folder(&path, None).await, "The file could not be shown."),
            Outside::Usual => {
                let answer = core.open_file(&path, None).await;
                if matches!(answer, Ok(false)) {
                    let text = "It is a program, and opening it would run it. Its folder is shown instead.";
                    notices::trouble("The file was not opened.", text);
                }
                (answer.map(|_| ()), "The file could not be opened.")
            }
        };
        if let Err(failure) = answer {
            notices::failed(title, &failure, &[]);
        }
    });
}

/// The commands about all changes.
pub(crate) fn add_to(table: &mut Table) {
    for id in [CommandId::FilterChanges, CommandId::GoToSummary, CommandId::Changes, CommandId::StashedChanges] {
        table.handle(id, Handler::Window);
    }
    table.handle(CommandId::DiscardAll, Handler::does(discard_all));
    table.handle(CommandId::StashAll, Handler::does(|| doing::run(Command::Stash { replace: false })));
}

fn discard_all() {
    let Some((repo, status)) = open::repo().and_then(|repo| repo.status().map(|status| (repo, status))) else { return };
    let paths = status.changes.iter().map(|change| change.path.clone()).collect();
    discard(repo, paths);
}

#[cfg(test)]
mod tests {
    use asya_for_git_model::SubmoduleState;

    use super::*;

    fn paths(names: &[&str]) -> Vec<RepoPath> {
        names.iter().map(|name| RepoPath::new(*name).unwrap()).collect()
    }

    fn chosen(selected: &Selected, all: &[RepoPath]) -> Vec<usize> {
        (0..all.len()).filter(|row| selected.has(&all[*row])).collect()
    }

    fn change(folder: &str, name: &str) -> ChangeRow {
        ChangeRow {
            path: RepoPath::new(format!("{folder}{name}")).unwrap(),
            folder: folder.into(),
            name: name.into(),
            from: None,
            kind: ChangeKind::Modified,
            conflict: None,
            submodule: None,
            is_untracked: false,
            tick: Tick::All,
        }
    }

    #[test]
    fn rows_are_selected_alone_by_ranges_and_one_by_one() {
        let all = paths(&["a", "b", "c", "d"]);
        let mut selected = Selected::default();
        selected.choose(&all, 1, Choice::Only);
        selected.choose(&all, 3, Choice::Range);
        assert_eq!(chosen(&selected, &all), [1, 2, 3]);
        selected.choose(&all, 0, Choice::Range);
        assert_eq!(chosen(&selected, &all), [0, 1], "a range keeps its beginning");
        selected.choose(&all, 3, Choice::Toggle);
        selected.choose(&all, 0, Choice::Toggle);
        assert_eq!(chosen(&selected, &all), [1, 3]);
        assert_eq!(selected.only(&all), None);
        selected.choose(&all, 9, Choice::Only);
        assert_eq!(chosen(&selected, &all), [1, 3], "a row that is not there changes nothing");
    }

    #[test]
    fn when_the_selected_file_goes_the_next_one_is_looked_at() {
        let all = paths(&["a", "b", "c"]);
        let mut selected = Selected::default();
        selected.keep(&all);
        assert_eq!(chosen(&selected, &all), [0], "the first, to begin with");
        selected.choose(&all, 1, Choice::Only);
        let left = paths(&["a", "c"]);
        selected.keep(&left);
        assert_eq!(selected.only(&left), Some(&left[1]));
        selected.keep(&[]);
        assert_eq!(selected.only(&[]), None);
    }

    #[test]
    fn a_row_is_read_out_with_all_that_is_seen() {
        let mut row = change("src/", "bow.rs");
        assert_eq!(spoken(&row), "src/bow.rs, modified, included");
        (row.kind, row.from, row.tick) = (ChangeKind::Renamed, Some("src/old.rs".into()), Tick::Some);
        assert_eq!(spoken(&row), "src/bow.rs, renamed, before: src/old.rs, partly included");
        row = change("", "hull");
        row.submodule = Some(SubmoduleState { commit: true, changes: false, untracked: true });
        row.tick = Tick::Nothing;
        assert_eq!(spoken(&row), "hull, modified, submodule with another commit and new files, not included");
    }

    #[test]
    fn the_count_says_what_is_hidden() {
        assert_eq!([found(3, 3, false), found(1, 3, false), found(1, 1, false)], ["3 files", "1 of 3 files", "1 file"]);
        assert!(found(5, 5, true).contains("no commit"));
    }

    #[test]
    fn files_folders_and_endings_are_ignored() {
        let all = paths(&["build/plan.log", "b.log"]);
        assert_eq!(ignored(&all, Ignore::Files).len(), 2);
        assert_eq!(ignored(&all, Ignore::Folder), [Ignored::Folder(RepoPath::new("build").unwrap())]);
        assert_eq!(ignored(&all, Ignore::Ending), [Ignored::Ending("log".into())]);
        assert!(ignored(&paths(&["LICENSE"]), Ignore::Folder).is_empty() && ignored(&paths(&["LICENSE"]), Ignore::Ending).is_empty());
    }

    #[test]
    fn lines_are_given_for_each_hunk_in_order() {
        assert_eq!(by_hunk(3, vec![(1, vec![4, 2]), (1, vec![2])]), [vec![], vec![2, 4], vec![]]);
        assert_eq!(by_hunk(0, vec![(1, vec![0])]), [vec![], vec![0]]);
    }
}
