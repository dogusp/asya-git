//! `ChangeList`: the changed files in the tab "Changes", and what is done with them. What is decided is in `changing.rs`.

use core::pin::Pin;
use std::path::PathBuf;

use asya_for_git_core::{ChangeFilter, Changes, Command, Compared, Event, Part, Tick, Wanted};
use asya_for_git_model::{ChangeKind, RepoPath, RepositoryId};
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QString, QVariant};

use super::values::{list_model, text};
use crate::{
    asking::Asking,
    changing::{self, Choice, Ignore, Outside, Row, Selected},
    desk::{self, News},
    diff::{self, Spot, Target},
    doing, open,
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
        #[qml_singleton]
        #[qproperty(bool, ready, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, clean, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, found, READ, NOTIFY = shown_changed)]
        #[qproperty(i32, tick, READ, NOTIFY = shown_changed)]
        #[qproperty(i32, current, READ, NOTIFY = shown_changed)]
        #[qproperty(i32, selected, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, path, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, folder, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, ending, READ, NOTIFY = shown_changed)]
        #[qproperty(i32, total, READ, NOTIFY = shown_changed)]
        #[qproperty(i32, hidden, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, can_ignore, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, can_open, READ, NOTIFY = shown_changed)]
        type ChangeList = super::ChangeListRust;

        /// Something beside the rows is another than before.
        #[qsignal]
        fn shown_changed(self: Pin<&mut ChangeList>);

        /// Only files with this text in their path, and of the kinds that are on; none on shows all.
        #[qinvokable]
        fn filter(self: Pin<&mut ChangeList>, text: &QString, is_new: bool, changed: bool, deleted: bool, chosen: bool);

        /// Selects rows, as `ListPane.chosen` tells it.
        #[qinvokable]
        fn choose(self: Pin<&mut ChangeList>, row: i32, choice: i32);
        #[qinvokable]
        fn choose_all(self: Pin<&mut ChangeList>);

        /// The check box of one row.
        #[qinvokable]
        fn include(self: &ChangeList, row: i32, is_included: bool);

        /// The check boxes of all selected rows turn to what this row's is not.
        #[qinvokable]
        fn toggle(self: &ChangeList, row: i32);

        /// The check box over the list.
        #[qinvokable]
        fn include_all(self: &ChangeList, is_included: bool);

        /// Discards the changes of the selected files, after a question.
        #[qinvokable]
        fn discard(self: &ChangeList);

        /// Ignores the selected files from now on: "files", "folder" or "ending".
        #[qinvokable]
        fn ignore(self: &ChangeList, what: &QString);

        /// Opens the selected file in another program: "editor", "usual" or "folder".
        #[qinvokable]
        fn open_outside(self: &ChangeList, program: &QString);
    }

    unsafe extern "RustQt" {
        #[inherit]
        #[cxx_name = "beginInsertRows"]
        unsafe fn begin_insert_rows(self: Pin<&mut ChangeList>, parent: &QModelIndex, first: i32, last: i32);

        #[inherit]
        #[cxx_name = "endInsertRows"]
        fn end_insert_rows(self: Pin<&mut ChangeList>);

        #[inherit]
        #[cxx_name = "beginRemoveRows"]
        unsafe fn begin_remove_rows(self: Pin<&mut ChangeList>, parent: &QModelIndex, first: i32, last: i32);

        #[inherit]
        #[cxx_name = "endRemoveRows"]
        fn end_remove_rows(self: Pin<&mut ChangeList>);

        #[inherit]
        #[cxx_name = "beginMoveRows"]
        unsafe fn begin_move_rows(
            self: Pin<&mut ChangeList>,
            from: &QModelIndex,
            first: i32,
            last: i32,
            to: &QModelIndex,
            before: i32,
        ) -> bool;

        #[inherit]
        #[cxx_name = "endMoveRows"]
        fn end_move_rows(self: Pin<&mut ChangeList>);

        #[inherit]
        #[cxx_name = "beginResetModel"]
        unsafe fn begin_reset_model(self: Pin<&mut ChangeList>);

        #[inherit]
        #[cxx_name = "endResetModel"]
        fn end_reset_model(self: Pin<&mut ChangeList>);

        #[inherit]
        fn index(self: &ChangeList, row: i32, column: i32, parent: &QModelIndex) -> QModelIndex;

        #[inherit]
        #[qsignal]
        #[cxx_name = "dataChanged"]
        fn data_changed(self: Pin<&mut ChangeList>, first: &QModelIndex, last: &QModelIndex, roles: &QVector_i32);
    }

    extern "RustQt" {
        #[qinvokable]
        #[cxx_override]
        fn data(self: &ChangeList, index: &QModelIndex, role: i32) -> QVariant;

        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "roleNames"]
        fn role_names(self: &ChangeList) -> QHash_i32_QByteArray;

        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "rowCount"]
        fn row_count(self: &ChangeList, parent: &QModelIndex) -> i32;
    }

    impl cxx_qt::Threading for ChangeList {}
    impl cxx_qt::Initialize for ChangeList {}
}

const ROLES: [&str; 9] = ["folder", "name", "before", "change", "submodule", "tick", "selected", "path", "spoken"];

/// Behind [`qobject::ChangeList`].
#[derive(Default)]
pub struct ChangeListRust {
    rows: Vec<Row>,
    filter: ChangeFilter,
    changes: Option<Changes>,
    asking: Asking,
    marked: Selected,
    /// The repository and worktree that the rows are of.
    of: Option<(RepositoryId, PathBuf)>,
    around: Around,
    /// The repository was read.
    ready: bool,
    /// Nothing has changed.
    clean: bool,
    found: QString,
    /// As `CheckBox` has it: 0 off, 1 on, 2 half.
    tick: i32,
    /// The row of the only selected file, or -1.
    current: i32,
    /// How many are selected.
    selected: i32,
    /// Of the first selected one: its path, folder and ending, for the menu.
    path: QString,
    folder: QString,
    ending: QString,
    /// How many files have changed, shown or not.
    total: i32,
    /// How many files go into the commit though the filter hides them.
    hidden: i32,
    can_ignore: bool,
    can_open: bool,
}

/// What stands beside the rows.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Around {
    is_ready: bool,
    is_clean: bool,
    found: String,
    tick: i32,
    current: i32,
    selected: i32,
    path: String,
    folder: String,
    ending: String,
    total: i32,
    hidden: i32,
    can_ignore: bool,
    can_open: bool,
}

list_model!(qobject::ChangeList, Row, ROLES, cell);

/// As `CheckBox.State` counts them.
const fn box_state(tick: Tick) -> i32 {
    match tick {
        Tick::Nothing => 0,
        Tick::All => 1,
        Tick::Some => 2,
    }
}

fn cell(row: &Row, role: &str) -> QVariant {
    let change = &row.change;
    match role {
        "folder" => text(&change.folder),
        "name" => text(&change.name),
        "before" => text(change.from.as_deref().unwrap_or_default()),
        "change" => text(changing::state(change)),
        "submodule" => text(&changing::submodule(change).unwrap_or_default()),
        "tick" => QVariant::from(&box_state(change.tick)),
        "selected" => QVariant::from(&row.is_selected),
        "path" => text(&change.path.to_string()),
        "spoken" => text(&changing::spoken(change)),
        _ => QVariant::default(),
    }
}

fn number(count: usize) -> i32 {
    i32::try_from(count).unwrap_or(i32::MAX)
}

fn around(rows: &[Row], changes: &Changes) -> Around {
    let selected: Vec<_> = rows.iter().enumerate().filter(|(_, row)| row.is_selected).collect();
    let first = selected.first().map(|(_, row)| &row.change);
    Around {
        is_ready: true,
        is_clean: changes.all() == 0,
        found: changing::found(rows.len(), changes.all(), changes.is_cut_off()),
        tick: box_state(changes.tick_all()),
        current: if let [(row, _)] = selected.as_slice() { number(*row) } else { -1 },
        selected: number(selected.len()),
        path: first.map(|change| change.path.to_string()).unwrap_or_default(),
        folder: first.and_then(|change| changing::folder(&change.path)).map(|folder| folder.to_string()).unwrap_or_default(),
        ending: first.and_then(|change| change.path.extension()).unwrap_or_default(),
        total: number(changes.all()),
        hidden: number(changes.chosen_and_hidden()),
        // What Git knows stays known to it, whatever is ignored.
        can_ignore: !selected.is_empty() && selected.iter().all(|(_, row)| row.change.is_untracked),
        can_open: selected.len() == 1 && first.is_some_and(|change| change.kind != ChangeKind::Deleted),
    }
}

impl qobject::ChangeList {
    /// Asks for the list again. It is filtered beside Qt's thread: there can be very many files.
    fn look_again(mut self: Pin<&mut Self>) {
        let Some(repo) = open::repo() else {
            self.as_mut().rust_mut().asking.forget();
            self.take(None);
            return;
        };
        let (thread, filter) = (self.qt_thread(), self.filter.clone());
        let question = async move { repo.filtered_changes(filter).await };
        // It fails only if the app ends.
        self.as_mut().rust_mut().asking.ask(thread, question, |object, changes| object.take(changes.ok().flatten()));
    }

    fn take(mut self: Pin<&mut Self>, changes: Option<Changes>) {
        self.as_mut().rust_mut().changes = changes;
        self.draw();
    }

    /// Shows what is known, with the rows that are selected now.
    fn draw(mut self: Pin<&mut Self>) {
        let Some((repo, changes)) = open::repo().zip(self.changes.clone()) else {
            self.as_mut().show_rows(&[]);
            diff::show(Spot::Changes, None);
            self.show_around(Around { current: -1, ..Around::default() });
            return;
        };
        let all: Vec<RepoPath> = changes.paths(0..changes.count());
        self.as_mut().rust_mut().marked.keep(&all);
        let rows: Vec<_> = changes
            .window(0, changes.count())
            .into_iter()
            .map(|change| Row { is_selected: self.marked.has(&change.path), change })
            .collect();
        self.as_mut().show_rows(&rows);
        let status = repo.status();
        let wanted = self.marked.only(&all).and_then(|path| status.as_ref()?.changes.iter().find(|change| change.path == *path));
        let target = wanted.map(|change| Target { repo, compared: Compared::WorkingTree, file: Wanted::from(change) });
        diff::show(Spot::Changes, target);
        self.show_around(around(&rows, &changes));
    }

    fn show_around(mut self: Pin<&mut Self>, next: Around) {
        if next == self.around {
            return;
        }
        {
            let mut object = self.as_mut().rust_mut();
            (object.ready, object.clean, object.tick) = (next.is_ready, next.is_clean, next.tick);
            (object.current, object.selected) = (next.current, next.selected);
            (object.total, object.hidden) = (next.total, next.hidden);
            (object.can_ignore, object.can_open) = (next.can_ignore, next.can_open);
            object.found = QString::from(&next.found);
            object.path = QString::from(&next.path);
            object.folder = QString::from(&next.folder);
            object.ending = QString::from(&next.ending);
            object.around = next;
        }
        self.shown_changed();
    }

    fn filter(mut self: Pin<&mut Self>, text: &QString, is_new: bool, changed: bool, deleted: bool, chosen: bool) {
        self.as_mut().rust_mut().filter = ChangeFilter { text: text.to_string(), new: is_new, changed, deleted, chosen };
        self.look_again();
    }

    fn paths(&self) -> Vec<RepoPath> {
        self.rows.iter().map(|row| row.change.path.clone()).collect()
    }

    fn marked_paths(&self) -> Vec<RepoPath> {
        self.rows.iter().filter(|row| row.is_selected).map(|row| row.change.path.clone()).collect()
    }

    fn row(&self, row: i32) -> Option<&Row> {
        self.rows.get(usize::try_from(row).ok()?)
    }

    fn choose(mut self: Pin<&mut Self>, row: i32, choice: i32) {
        let Ok(row) = usize::try_from(row) else { return };
        let all = self.paths();
        self.as_mut().rust_mut().marked.choose(&all, row, Choice::numbered(choice));
        self.draw();
    }

    fn choose_all(mut self: Pin<&mut Self>) {
        let all = self.paths();
        self.as_mut().rust_mut().marked.choose_all(&all);
        self.draw();
    }

    fn include(&self, row: i32, is_included: bool) {
        if let (Some(repo), Some(row)) = (open::repo(), self.row(row)) {
            repo.choose(&[row.change.path.clone()], is_included);
        }
    }

    fn toggle(&self, row: i32) {
        let (Some(repo), Some(row)) = (open::repo(), self.row(row)) else { return };
        let is_included = row.change.tick != Tick::All;
        let paths = if row.is_selected { self.marked_paths() } else { vec![row.change.path.clone()] };
        repo.choose(&paths, is_included);
    }

    fn include_all(&self, is_included: bool) {
        if let Some(repo) = open::repo() {
            repo.choose_all(is_included);
        }
    }

    fn discard(&self) {
        if let Some(repo) = open::repo() {
            changing::discard(repo, self.marked_paths());
        }
    }

    fn ignore(&self, what: &QString) {
        let what = match what.to_string().as_str() {
            "folder" => Ignore::Folder,
            "ending" => Ignore::Ending,
            _ => Ignore::Files,
        };
        let ignored = changing::ignored(&self.marked_paths(), what);
        if !ignored.is_empty() {
            doing::run(Command::Ignore(ignored));
        }
    }

    fn open_outside(&self, program: &QString) {
        let program = match program.to_string().as_str() {
            "editor" => Outside::Editor,
            "folder" => Outside::Folder,
            _ => Outside::Usual,
        };
        if let (Some(repo), [path]) = (open::repo(), self.marked_paths().as_slice()) {
            changing::open_outside(&repo, path, program);
        }
    }
}

impl cxx_qt::Initialize for qobject::ChangeList {
    fn initialize(self: Pin<&mut Self>) {
        open::events().listen(self.qt_thread(), |object, event| {
            if let Event::Changed(id, Part::Status) = event
                && open::is_open(id)
            {
                object.look_again();
            }
        });
        desk::news().listen(self.qt_thread(), |mut object, news| {
            let of = || open::repo().map(|repo| (repo.id(), repo.folder()));
            if news == News::Repository && object.of != of() {
                {
                    let mut object = object.as_mut().rust_mut();
                    (object.marked, object.of) = (Selected::default(), of());
                    // Those of the one before are not for this one.
                    object.changes = None;
                }
                object.as_mut().draw();
                object.look_again();
            }
        });
        self.look_again();
    }
}
