//! The list of changed files as the sidebar shows it: filtered, and by window, as there can be a hundred thousand.

use std::sync::Arc;

use asya_for_git_model::{Change, ChangeKind, Conflict, RepoPath, Status, SubmoduleState, Tracking};

use crate::selection::{Selection, Tick};

/// What of the files is shown.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[allow(clippy::struct_excessive_bools, reason = "each is a switch of the filter")]
pub struct ChangeFilter {
    /// These letters are in the path, large or small.
    pub text: String,
    /// Only new ones. Of these four switches those that are on count together; none on shows all.
    pub new: bool,
    /// Only changed ones.
    pub changed: bool,
    /// Only deleted ones.
    pub deleted: bool,
    /// Only chosen ones, whole or in part.
    pub chosen: bool,
}

impl ChangeFilter {
    fn shows(&self, change: &Change, selection: &Selection) -> bool {
        let kinds = [self.new, self.changed, self.deleted];
        let is_kind = match change.kind {
            ChangeKind::Added | ChangeKind::Copied => self.new,
            ChangeKind::Deleted => self.deleted,
            _ => self.changed,
        };
        let has_kind = is_kind || !kinds.contains(&true);
        let has_choice = !self.chosen || selection.tick(&change.path) != Tick::Nothing;
        has_kind && has_choice && (self.text.is_empty() || has_text(change, &self.text.to_lowercase()))
    }
}

fn has_text(change: &Change, text: &str) -> bool {
    let has = |path: &RepoPath| path.to_string().to_lowercase().contains(text);
    has(&change.path) || change.from.as_ref().is_some_and(has)
}

/// A file in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeRow {
    /// What it is known by.
    pub path: RepoPath,
    /// Its folder with a slash at the end, for people. Empty at the root.
    pub folder: String,
    /// Its name, for people.
    pub name: String,
    /// Its path before, if it has another one now.
    pub from: Option<String>,
    /// What happened.
    pub kind: ChangeKind,
    /// The conflict.
    pub conflict: Option<Conflict>,
    /// What differs in a submodule.
    pub submodule: Option<SubmoduleState>,
    /// Git does not know it yet.
    pub is_untracked: bool,
    /// Its check box.
    pub tick: Tick,
}

/// The list at one moment.
#[derive(Debug, Clone)]
pub struct Changes {
    status: Arc<Status>,
    selection: Arc<Selection>,
    shown: Vec<usize>,
}

impl Changes {
    pub(crate) fn new(status: Arc<Status>, selection: Arc<Selection>, filter: &ChangeFilter) -> Self {
        let shown = (0..status.changes.len()).filter(|&at| filter.shows(&status.changes[at], &selection)).collect();
        Self { status, selection, shown }
    }

    /// How many rows there are.
    #[must_use]
    pub fn count(&self) -> usize {
        self.shown.len()
    }

    /// The rows from one on, as many as there are up to `count`.
    #[must_use]
    pub fn window(&self, from: usize, count: usize) -> Vec<ChangeRow> {
        self.shown.iter().skip(from).take(count).map(|&at| self.row(&self.status.changes[at])).collect()
    }

    fn row(&self, change: &Change) -> ChangeRow {
        ChangeRow {
            path: change.path.clone(),
            folder: change.path.folder(),
            name: change.path.file_name(),
            from: change.from.as_ref().map(ToString::to_string),
            kind: change.kind,
            conflict: change.conflict,
            submodule: change.submodule,
            is_untracked: change.tracking == Tracking::Untracked,
            tick: self.selection.tick(&change.path),
        }
    }

    /// The row of a file, to keep the choice of the view.
    #[must_use]
    pub fn row_of(&self, path: &RepoPath) -> Option<usize> {
        self.shown.iter().position(|&at| self.status.changes[at].path == *path)
    }

    /// The files of these rows, for a command.
    #[must_use]
    pub fn paths(&self, rows: impl IntoIterator<Item = usize>) -> Vec<RepoPath> {
        rows.into_iter().filter_map(|row| self.shown.get(row)).map(|&at| self.status.changes[at].path.clone()).collect()
    }

    /// All files that changed, shown or not.
    #[must_use]
    pub fn all(&self) -> usize {
        self.status.cut_off.unwrap_or(self.status.changes.len())
    }

    /// Whether more files changed than can be listed. Those that are not listed are in no commit.
    #[must_use]
    pub fn is_cut_off(&self) -> bool {
        self.status.cut_off.is_some()
    }

    /// The check box over the list.
    #[must_use]
    pub fn tick_all(&self) -> Tick {
        self.selection.tick_all(&self.status)
    }

    /// How many files go into the commit, whole or in part: "Commit 3 files".
    #[must_use]
    pub fn chosen(&self) -> usize {
        self.status.changes.iter().filter(|change| self.selection.tick(&change.path) != Tick::Nothing).count()
    }

    /// How many of these the filter hides. Before a commit the user is asked about them, if the setting says so.
    #[must_use]
    pub fn chosen_and_hidden(&self) -> usize {
        let shown = self.shown.iter().filter(|&&at| self.selection.tick(&self.status.changes[at].path) != Tick::Nothing).count();
        self.chosen() - shown
    }
}

#[cfg(test)]
mod tests {
    use asya_for_git_model::{BranchName, Head};

    use super::*;

    fn changes(filter: &ChangeFilter, without: &[&str]) -> Changes {
        let change = |(name, kind): (&str, ChangeKind)| Change {
            path: RepoPath::new(name).unwrap(),
            from: (kind == ChangeKind::Renamed).then(|| RepoPath::new("old/Boat.rs").unwrap()),
            kind,
            tracking: Tracking::Tracked,
            conflict: None,
            submodule: None,
            staged: false,
        };
        let list = [("bow.rs", ChangeKind::Renamed), ("new.rs", ChangeKind::Added), ("src/gone.rs", ChangeKind::Deleted)];
        let status = Status {
            head: Head::Unborn(BranchName::new("main").unwrap()),
            upstream: None,
            changes: list.into_iter().map(change).collect(),
            cut_off: None,
            operation: None,
        };
        let mut selection = Selection::default();
        for name in without {
            selection.set(&RepoPath::new(*name).unwrap(), false);
        }
        Changes::new(Arc::new(status), Arc::new(selection), filter)
    }

    fn names(changes: &Changes) -> Vec<String> {
        changes.window(0, 10).into_iter().map(|row| row.folder + &row.name).collect()
    }

    #[test]
    fn the_filter_looks_at_both_names() {
        assert_eq!(names(&changes(&ChangeFilter { text: "BOAT".into(), ..ChangeFilter::default() }, &[])), ["bow.rs"]);
        assert_eq!(names(&changes(&ChangeFilter { text: "src/".into(), ..ChangeFilter::default() }, &[])), ["src/gone.rs"]);
    }

    #[test]
    fn switches_count_together() {
        let filter = ChangeFilter { new: true, deleted: true, ..ChangeFilter::default() };
        assert_eq!(names(&changes(&filter, &[])), ["new.rs", "src/gone.rs"]);
        let filter = ChangeFilter { chosen: true, ..ChangeFilter::default() };
        assert_eq!(names(&changes(&filter, &["new.rs"])), ["bow.rs", "src/gone.rs"]);
    }

    #[test]
    fn what_is_hidden_is_still_counted() {
        let changes = changes(&ChangeFilter { text: "new".into(), ..ChangeFilter::default() }, &["bow.rs"]);
        assert_eq!((changes.count(), changes.chosen(), changes.chosen_and_hidden(), changes.all()), (1, 2, 1, 3));
        assert_eq!(changes.window(5, 5), []);
        assert_eq!(changes.row_of(&RepoPath::new("new.rs").unwrap()), Some(0));
    }
}
