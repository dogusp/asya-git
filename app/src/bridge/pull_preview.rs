//! `PullPreview`: what a pull request of the branch that is checked out would have in it: its files, and in the properties the rest. What is decided is in
//! `previewing.rs`.

use core::pin::Pin;

use asya_for_git_core::{Action, Ahead, Compared, Event, FileChange, MergePreview, Part, Repo, Wanted};
use asya_for_git_model::{BranchName, Failure, RepoPath, Revision};
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QString, QVariant};

use super::{
    commit_details::{self, FileRow},
    repository_finder::told,
    values::{list_model, text},
};
use crate::{
    asking::Asking,
    at_service, branching,
    diff::{self, Spot, Target},
    open,
    previewing::{self, Base, Outcome},
    rows::Row,
};

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!(<QtCore/QAbstractListModel>);
        /// Qt's base of list models.
        type QAbstractListModel;

        include!("cxx-qt-lib/qhash.h");
        /// Roles and their names.
        type QHash_i32_QByteArray = cxx_qt_lib::QHash<cxx_qt_lib::QHashPair_i32_QByteArray>;
        include!("cxx-qt-lib/qmodelindex.h");
        /// A place in a model.
        type QModelIndex = cxx_qt_lib::QModelIndex;
        include!("cxx-qt-lib/qstring.h");
        /// Text.
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qvariant.h");
        /// Any value.
        type QVariant = cxx_qt_lib::QVariant;
        include!("cxx-qt-lib/qvector.h");
        /// Numbers of roles.
        type QVector_i32 = cxx_qt_lib::QVector<i32>;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[base = QAbstractListModel]
        #[qml_element]
        #[qproperty(QString, title, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, branch, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, target, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, counts, READ, NOTIFY = shown_changed)]
        #[qproperty(i32, added, READ, NOTIFY = shown_changed)]
        #[qproperty(i32, removed, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, words, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, warns, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, mergeable, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, loading, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, problem, READ, NOTIFY = shown_changed)]
        #[qproperty(i32, current, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, action, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, reason, READ, NOTIFY = shown_changed)]
        type PullPreview = super::PullPreviewRust;

        /// Something of it is another than before.
        #[qsignal]
        fn shown_changed(self: Pin<&mut PullPreview>);

        /// Takes the branch with this full name as the one it goes into.
        #[qinvokable]
        fn go_into(self: Pin<&mut PullPreview>, reference: &QString);

        /// Shows the diff of a file.
        #[qinvokable]
        fn choose(self: Pin<&mut PullPreview>, row: i32);

        /// Begins it at the service, or shows the one that is there.
        #[qinvokable]
        fn begin(self: &PullPreview);
    }

    unsafe extern "RustQt" {
        #[inherit]
        #[cxx_name = "beginInsertRows"]
        unsafe fn begin_insert_rows(self: Pin<&mut PullPreview>, parent: &QModelIndex, first: i32, last: i32);

        #[inherit]
        #[cxx_name = "endInsertRows"]
        fn end_insert_rows(self: Pin<&mut PullPreview>);

        #[inherit]
        #[cxx_name = "beginRemoveRows"]
        unsafe fn begin_remove_rows(self: Pin<&mut PullPreview>, parent: &QModelIndex, first: i32, last: i32);

        #[inherit]
        #[cxx_name = "endRemoveRows"]
        fn end_remove_rows(self: Pin<&mut PullPreview>);

        #[inherit]
        #[cxx_name = "beginMoveRows"]
        unsafe fn begin_move_rows(
            self: Pin<&mut PullPreview>,
            from: &QModelIndex,
            first: i32,
            last: i32,
            to: &QModelIndex,
            before: i32,
        ) -> bool;

        #[inherit]
        #[cxx_name = "endMoveRows"]
        fn end_move_rows(self: Pin<&mut PullPreview>);

        #[inherit]
        #[cxx_name = "beginResetModel"]
        unsafe fn begin_reset_model(self: Pin<&mut PullPreview>);

        #[inherit]
        #[cxx_name = "endResetModel"]
        fn end_reset_model(self: Pin<&mut PullPreview>);

        #[inherit]
        fn index(self: &PullPreview, row: i32, column: i32, parent: &QModelIndex) -> QModelIndex;

        #[inherit]
        #[qsignal]
        #[cxx_name = "dataChanged"]
        fn data_changed(self: Pin<&mut PullPreview>, first: &QModelIndex, last: &QModelIndex, roles: &QVector_i32);
    }

    extern "RustQt" {
        #[qinvokable]
        #[cxx_override]
        fn data(self: &PullPreview, index: &QModelIndex, role: i32) -> QVariant;

        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "roleNames"]
        fn role_names(self: &PullPreview) -> QHash_i32_QByteArray;

        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "rowCount"]
        fn row_count(self: &PullPreview, parent: &QModelIndex) -> i32;
    }

    impl cxx_qt::Threading for PullPreview {}
    impl cxx_qt::Initialize for PullPreview {}
}

/// Behind [`qobject::PullPreview`].
pub struct PullPreviewRust {
    asking: Asking,
    /// The one that was open when the dialog opened, whatever is open later.
    repo: Option<Repo>,
    /// The full name of the branch it goes into, and what that means.
    chosen: Option<(String, Base)>,
    rows: Vec<PreviewRow>,
    title: QString,
    branch: QString,
    target: QString,
    counts: QString,
    added: i32,
    removed: i32,
    words: QString,
    warns: bool,
    /// Git can do it alone.
    mergeable: bool,
    loading: bool,
    problem: QString,
    current: i32,
    action: QString,
    /// Why it can't be begun. Empty if it can.
    reason: QString,
}

impl Default for PullPreviewRust {
    fn default() -> Self {
        Self {
            asking: Asking::default(),
            repo: open::repo(),
            chosen: None,
            rows: Vec::new(),
            title: QString::default(),
            branch: QString::default(),
            target: QString::default(),
            counts: QString::default(),
            added: 0,
            removed: 0,
            words: QString::default(),
            warns: false,
            mergeable: false,
            loading: false,
            problem: QString::default(),
            current: -1,
            action: QString::default(),
            reason: QString::default(),
        }
    }
}

impl Drop for PullPreviewRust {
    fn drop(&mut self) {
        diff::show(Spot::Preview, None);
    }
}

/// A file, and whether it needs a decision when it is merged.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PreviewRow {
    file: FileRow,
    conflicts: bool,
}

impl Row for PreviewRow {
    type Key = RepoPath;

    fn key(&self) -> RepoPath {
        self.file.key()
    }
}

list_model!(qobject::PullPreview, PreviewRow, commit_details::ROLES, cell);

fn cell(row: &PreviewRow, role: &str) -> QVariant {
    match role {
        "change" if row.conflicts => text("conflicted"),
        "spoken" if row.conflicts => text(&format!("{}, in conflict", commit_details::spoken(&row.file.0))),
        _ => commit_details::cell(&row.file, role),
    }
}

fn rows(files: Vec<FileChange>, conflicts: &[RepoPath]) -> Vec<PreviewRow> {
    files.into_iter().map(|file| PreviewRow { conflicts: conflicts.contains(&file.path), file: FileRow(file) }).collect()
}

fn compared(base: &Base) -> Compared {
    Compared::SinceParted(base.compared.clone(), Revision::Head)
}

async fn read(repo: Repo, base: Base) -> Result<(Ahead, Vec<FileChange>), Failure> {
    let ahead = repo.look_ahead(&base.compared).await?;
    // Two histories that never met have nothing since they parted.
    let files = if ahead.preview == MergePreview::Unrelated { Vec::new() } else { repo.files(&compared(&base)).await? };
    Ok((ahead, files))
}

/// A commit, a push or a publish makes it another one.
fn action(repo: &Repo) -> String {
    let first = at_service::sends_first(repo.remote_button().as_ref());
    previewing::action(at_service::here(repo).is_some(), first, repo.account().map(|account| account.service.name()))
}

impl PullPreviewRust {
    /// The words that go by the service and the branch.
    fn name(&mut self, outcome: Option<&Outcome>) {
        let Some(repo) = &self.repo else { return };
        let service = repo.account().map(|account| account.service);
        let has_request = at_service::here(repo).is_some();
        self.branch = QString::from(&repo.branch().map(|branch| branch.to_string()).unwrap_or_default());
        self.title = QString::from(&format!("Preview {}", service.map_or("pull request", |service| service.words().pull_request)));
        self.action = QString::from(&action(repo));
        let possible = repo.possible();
        let why_not = possible.why_not(Action::PullRequest);
        let reason = match (outcome, &self.chosen) {
            (Some(outcome), Some((_, base))) => previewing::hindered(why_not, has_request, outcome, base),
            _ => Some("It is still being looked at".to_owned()),
        };
        self.reason = QString::from(&reason.unwrap_or_default());
    }

    fn take(&mut self, outcome: &Outcome, counts: &str) {
        self.words = QString::from(&outcome.words);
        self.warns = outcome.warns;
        self.mergeable = outcome.can && !outcome.warns;
        self.counts = QString::from(counts);
    }
}

impl qobject::PullPreview {
    fn start(mut self: Pin<&mut Self>) {
        let Some(repo) = self.repo.clone() else { return };
        let all = branching::rows(&repo);
        let default = repo.known_branches().and_then(|branches| branches.matching("").default);
        let request = at_service::here(&repo);
        let first = previewing::first(&all, default.as_ref(), request.as_ref().map(|request| &request.into));
        if let Some(reference) = first.map(|row| row.reference.to_string()) {
            self.go_into(&QString::from(&reference));
        } else {
            {
                let mut this = self.as_mut().rust_mut();
                this.name(None);
                this.problem = QString::from("Choose the branch it goes into: it is not known which one is the default.");
                this.reason = QString::from("No branch is chosen to merge into");
            }
            self.shown_changed();
        }
    }

    fn go_into(mut self: Pin<&mut Self>, reference: &QString) {
        let Some(repo) = self.repo.clone() else { return };
        let reference = reference.to_string();
        let all = branching::rows(&repo);
        let Some(row) = all.iter().find(|row| row.reference.to_string() == reference) else { return };
        let remotes: Vec<_> = repo.remotes().into_iter().map(|remote| remote.name).collect();
        let base = previewing::base(row, &all, &remotes);
        let is_other = self.chosen.as_ref().is_none_or(|(known, _)| *known != reference);
        {
            let mut this = self.as_mut().rust_mut();
            this.target = QString::from(&base.name);
            this.chosen = Some((reference, base.clone()));
            this.loading = true;
            this.problem = QString::default();
            if is_other {
                // Nothing of the one before may be taken for this one's.
                this.take(&Outcome::default(), "");
                (this.added, this.removed, this.current) = (0, 0, -1);
            }
            this.name(None);
        }
        if is_other {
            self.as_mut().show_rows(&[]);
            diff::show(Spot::Preview, None);
        }
        self.as_mut().shown_changed();
        let thread = self.qt_thread();
        self.rust_mut().asking.ask(thread, read(repo, base), |object, answer| object.answered(answer));
    }

    fn answered(mut self: Pin<&mut Self>, answer: Result<(Ahead, Vec<FileChange>), Failure>) {
        let (ahead, files) = match answer {
            Ok(found) => found,
            Err(failure) => {
                self.as_mut().show_rows(&[]);
                diff::show(Spot::Preview, None);
                {
                    let mut this = self.as_mut().rust_mut();
                    this.take(&Outcome::default(), "");
                    (this.added, this.removed, this.current, this.loading) = (0, 0, -1, false);
                    this.problem = QString::from(&told(&failure));
                    this.reason = QString::from("It could not be compared");
                }
                self.shown_changed();
                return;
            }
        };
        // The file that is looked at stays, if it is still there.
        let looked_at = usize::try_from(self.current).ok().and_then(|row| self.rows.get(row)).map(Row::key);
        let outcome = previewing::outcome(&ahead, &self.target.to_string());
        let sum = |count: fn((u32, u32)) -> u32| {
            let all = files.iter().filter_map(|file| file.lines).map(count).fold(0_u32, u32::saturating_add);
            i32::try_from(all).unwrap_or(i32::MAX)
        };
        let (added, removed) = (sum(|lines| lines.0), sum(|lines| lines.1));
        let counts = previewing::counts(&ahead, files.len());
        let rows = rows(files, &outcome.conflicts);
        let place = looked_at.and_then(|path| rows.iter().position(|row| row.key() == path)).unwrap_or(0);
        self.as_mut().show_rows(&rows);
        {
            let mut this = self.as_mut().rust_mut();
            this.take(&outcome, &counts);
            (this.added, this.removed, this.loading) = (added, removed, false);
            this.name(Some(&outcome));
        }
        self.choose(i32::try_from(place).unwrap_or(0));
    }

    fn choose(mut self: Pin<&mut Self>, row: i32) {
        let file = usize::try_from(row).ok().and_then(|row| self.rows.get(row)).map(|row| Wanted::from(&row.file.0));
        let target = match (file, &self.chosen, &self.repo) {
            (Some(file), Some((_, base)), Some(repo)) => Some(Target { repo: repo.clone(), compared: compared(base), file }),
            _ => None,
        };
        self.as_mut().rust_mut().current = if target.is_some() { row } else { -1 };
        diff::show(Spot::Preview, target);
        self.shown_changed();
    }

    fn look_at_action(mut self: Pin<&mut Self>) {
        let Some(now) = self.repo.as_ref().map(|repo| QString::from(&action(repo))).filter(|now| *now != self.action) else { return };
        self.as_mut().rust_mut().action = now;
        self.shown_changed();
    }

    fn begin(&self) {
        if let (Some(repo), Some((_, base)), true) = (&self.repo, &self.chosen, self.reason.is_empty()) {
            at_service::show_or_begin(repo.clone(), base.there.clone());
        }
    }
}

impl cxx_qt::Initialize for qobject::PullPreview {
    fn initialize(self: Pin<&mut Self>) {
        open::events().listen(self.qt_thread(), |object, event| {
            // A commit, a fetch or a switch while it is looked at.
            let is_ours = |id| object.repo.as_ref().is_some_and(|repo| repo.id() == id);
            if matches!(event, Event::Changed(id, Part::Status) if is_ours(id)) {
                object.look_at_action();
            } else if matches!(event, Event::Changed(id, Part::Refs) if is_ours(id)) {
                match object.chosen.as_ref().map(|(reference, _)| QString::from(reference)) {
                    Some(reference) => object.go_into(&reference),
                    None => object.start(),
                }
            }
        });
        self.start();
    }
}

#[cfg(test)]
mod tests {
    use asya_for_git_model::ChangeKind;

    use super::*;

    #[test]
    fn a_file_in_conflict_is_marked() {
        let file = |path: &str| FileChange {
            path: RepoPath::new(path).unwrap(),
            from: None,
            kind: ChangeKind::Modified,
            modes: (Some(0o100_644), Some(0o100_644)),
            old: None,
            new: None,
            lines: Some((1, 1)),
        };
        let rows = rows(vec![file("bow.rs"), file("hull.rs")], &[RepoPath::new("hull.rs").unwrap()]);
        assert_eq!(rows.iter().map(|row| row.conflicts).collect::<Vec<_>>(), [false, true]);
    }
}
