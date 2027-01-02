//! `ChangeList`: the changed files in the tab "Changes", and what is done with them. What is decided is in `changing.rs`.

use core::pin::Pin;
use std::sync::Arc;

use asya_for_git_core::{ChangeFilter, ChangeRow, Changes, Command, Compared, Event, Part, Repo, Tick, Wanted};
use asya_for_git_model::RepoPath;
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QHash, QHashPair_i32_QByteArray, QModelIndex, QString, QVariant, QVector};

use super::values::{FIRST_ROLE, role_names, text};
use crate::{
    asking::Asking,
    changing::{self, Choice, ForMenu, Ignore, Listed, Outside, Selected, Shift},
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
        #[qproperty(QString, folder, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, ending, READ, NOTIFY = shown_changed)]
        #[qproperty(i32, total, READ, NOTIFY = shown_changed)]
        #[qproperty(i32, hidden, READ, NOTIFY = shown_changed)]
        #[qproperty(i32, menu_count, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, can_ignore, READ, NOTIFY = shown_changed)]
        #[qproperty(i32, menu_tick, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, can_keep_large, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, menu_can_open, READ, NOTIFY = shown_changed)]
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

        /// The check box of one row. If it is one of those that are selected, it is for all of them, as the Space bar is.
        #[qinvokable]
        fn include(self: &ChangeList, row: i32, is_included: bool);

        /// The check boxes of all selected rows turn to what this row's is not.
        #[qinvokable]
        fn toggle(self: &ChangeList, row: i32);

        /// The check box over the list.
        #[qinvokable]
        fn include_all(self: &ChangeList, is_included: bool);

        /// The menu opens: what it says and does is about the files that are selected now, whatever is selected later.
        #[qinvokable]
        fn menu_opens(self: Pin<&mut ChangeList>);

        /// The files of the menu go into the commit, or stay out of it.
        #[qinvokable]
        fn include_those(self: &ChangeList, is_included: bool);

        /// The paths of the files of the menu, one a line: whole, or as they are in the repository.
        #[qinvokable]
        fn paths(self: &ChangeList, is_whole: bool) -> QString;

        /// Lets Git LFS keep them from now on: "files", or all with this "ending".
        #[qinvokable]
        fn keep_large(self: &ChangeList, what: &QString);

        /// Discards the changes of the files of the menu, after a question.
        #[qinvokable]
        fn discard(self: &ChangeList);

        /// Ignores the files of the menu from now on: "files", "folder" or "ending".
        #[qinvokable]
        fn ignore(self: &ChangeList, what: &QString);

        /// Opens the selected file in the editor.
        #[qinvokable]
        fn open_selected(self: &ChangeList);

        /// Opens the file of the menu in another program: "editor", "usual" or "folder".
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
#[allow(clippy::struct_excessive_bools, reason = "each is a state of its own that the interface asks for")]
pub struct ChangeListRust {
    /// How many rows the view knows of.
    count: usize,
    listed: Arc<Listed>,
    of_all: OfAll,
    filter: ChangeFilter,
    changes: Option<Changes>,
    asking: Asking,
    marked: Selected,
    menu: ForMenu,
    /// The repository and worktree that the rows are of.
    of: Option<open::Spot>,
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
    /// How many files the menu is about, and of the first one its folder and ending.
    menu_count: i32,
    folder: QString,
    ending: QString,
    /// How many files have changed, shown or not.
    total: i32,
    /// How many files go into the commit though the filter hides them.
    hidden: i32,
    can_ignore: bool,
    /// Of the files of the menu, as `tick` has it.
    menu_tick: i32,
    /// Git LFS can keep them.
    can_keep_large: bool,
    menu_can_open: bool,
    /// Of the selected one.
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
    total: i32,
    hidden: i32,
    can_open: bool,
}

/// What is counted over all files, beside Qt's thread.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct OfAll {
    is_clean: bool,
    found: String,
    tick: i32,
    total: i32,
    hidden: i32,
}

/// An answer: the files, and how the view gets there from those it shows.
struct Answer {
    changes: Changes,
    listed: Arc<Listed>,
    shifts: Vec<Shift>,
    of_all: OfAll,
}

/// It takes a while with very many files.
fn answer(changes: Changes, shown: &[RepoPath]) -> Answer {
    let listed = Listed::new(changes.paths(0..changes.count()));
    let of_all = OfAll {
        is_clean: changes.all() == 0,
        found: changing::found(listed.len(), changes.all(), changes.is_cut_off()),
        tick: box_state(changes.tick_all()),
        total: number(changes.all()),
        hidden: number(changes.chosen_and_hidden()),
    };
    Answer { shifts: changing::shifts(shown, &listed), listed: Arc::new(listed), of_all, changes }
}

/// As `CheckBox.State` counts them.
const fn box_state(tick: Tick) -> i32 {
    match tick {
        Tick::Nothing => 0,
        Tick::All => 1,
        Tick::Some => 2,
    }
}

fn cell(change: &ChangeRow, is_selected: bool, role: &str) -> QVariant {
    match role {
        "folder" => text(&change.folder),
        "name" => text(&change.name),
        "before" => text(change.from.as_deref().unwrap_or_default()),
        "change" => text(changing::state(change)),
        "submodule" => text(&changing::submodule(change).unwrap_or_default()),
        "tick" => QVariant::from(&box_state(change.tick)),
        "selected" => QVariant::from(&is_selected),
        "path" => text(&change.path.to_string()),
        "spoken" => text(&changing::spoken(change)),
        _ => QVariant::default(),
    }
}

fn number(count: usize) -> i32 {
    i32::try_from(count).unwrap_or(i32::MAX)
}

fn around(changes: &Changes, of_all: &OfAll, selected: &[usize]) -> Around {
    let only = if let [place] = selected { changes.window(*place, 1).pop() } else { None };
    Around {
        is_ready: true,
        is_clean: of_all.is_clean,
        found: of_all.found.clone(),
        tick: of_all.tick,
        current: if let [place] = selected { number(*place) } else { -1 },
        selected: number(selected.len()),
        total: of_all.total,
        hidden: of_all.hidden,
        can_open: only.is_some_and(|change| changing::can_open(&change)),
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
        let (thread, filter, shown) = (self.qt_thread(), self.filter.clone(), Arc::clone(&self.listed));
        let question = async move {
            let changes = repo.filtered_changes(filter).await.ok().flatten()?;
            // It fails only if the app ends.
            tokio::task::spawn_blocking(move || answer(changes, &shown)).await.ok()
        };
        self.as_mut().rust_mut().asking.ask(thread, question, qobject::ChangeList::take);
    }

    fn take(mut self: Pin<&mut Self>, answer: Option<Answer>) {
        let Some(Answer { changes, listed, shifts, of_all }) = answer else {
            let shifts = if self.count > 0 { vec![Shift::Replace(0)] } else { Vec::new() };
            {
                let mut object = self.as_mut().rust_mut();
                (object.changes, object.listed, object.of_all) = (None, Arc::default(), OfAll::default());
            }
            self.as_mut().shift(&shifts);
            self.draw();
            return;
        };
        {
            let mut object = self.as_mut().rust_mut();
            object.marked.keep(&listed);
            (object.changes, object.listed, object.of_all) = (Some(changes), listed, of_all);
        }
        self.as_mut().shift(&shifts);
        self.draw();
    }

    /// Tells the view how the rows move. What is in them is that of the new list already; `draw` has all that are seen read again.
    fn shift(mut self: Pin<&mut Self>, shifts: &[Shift]) {
        let root = QModelIndex::default();
        for shift in shifts {
            let count = shift.count(self.count);
            // SAFETY: each range is not empty and lies within the rows as they are then, and the count becomes what is announced before the end is
            // told.
            unsafe {
                match *shift {
                    Shift::Remove { first, last } => self.as_mut().begin_remove_rows(&root, number(first), number(last)),
                    Shift::Insert { first, last } => self.as_mut().begin_insert_rows(&root, number(first), number(last)),
                    Shift::Move { from, to } => {
                        // Qt counts the place before which the row goes while it is still where it was.
                        let before = if to > from { to + 1 } else { to };
                        self.as_mut().begin_move_rows(&root, number(from), number(from), &root, number(before));
                    }
                    Shift::Replace(_) => self.as_mut().begin_reset_model(),
                }
            }
            self.as_mut().rust_mut().count = count;
            match shift {
                Shift::Remove { .. } => self.as_mut().end_remove_rows(),
                Shift::Insert { .. } => self.as_mut().end_insert_rows(),
                Shift::Move { .. } => self.as_mut().end_move_rows(),
                Shift::Replace(_) => self.as_mut().end_reset_model(),
            }
        }
    }

    /// Shows what is known, with the rows that are selected now.
    fn draw(mut self: Pin<&mut Self>) {
        if self.count > 0 {
            // A view reads only the rows that it has made.
            let root = QModelIndex::default();
            let (first, last) = (self.index(0, 0, &root), self.index(number(self.count - 1), 0, &root));
            self.as_mut().data_changed(&first, &last, &QVector::default());
        }
        let Some((repo, changes)) = open::repo().zip(self.changes.clone()) else {
            diff::show(Spot::Changes, None);
            self.show_around(Around { current: -1, ..Around::default() });
            return;
        };
        let status = repo.status();
        let wanted = self.marked.only().and_then(|path| status.as_ref()?.changes.iter().find(|change| change.path == *path));
        let target = wanted.map(|change| Target { repo, compared: Compared::WorkingTree, file: Wanted::from(change) });
        diff::show(Spot::Changes, target);
        let around = around(&changes, &self.of_all, &self.marked.places(&self.listed));
        self.show_around(around);
    }

    fn data(&self, index: &QModelIndex, role: i32) -> QVariant {
        let role = usize::try_from(role - FIRST_ROLE).ok().and_then(|role| ROLES.get(role));
        let change = self.row(index.row());
        role.zip(change).map(|(role, change)| cell(&change, self.marked.has(&change.path), role)).unwrap_or_default()
    }

    fn role_names(&self) -> QHash<QHashPair_i32_QByteArray> {
        role_names(&ROLES)
    }

    fn row_count(&self, parent: &QModelIndex) -> i32 {
        if parent.is_valid() { 0 } else { number(self.count) }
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
            object.can_open = next.can_open;
            object.found = QString::from(&next.found);
            object.around = next;
        }
        self.shown_changed();
    }

    fn filter(mut self: Pin<&mut Self>, text: &QString, is_new: bool, changed: bool, deleted: bool, chosen: bool) {
        self.as_mut().rust_mut().filter = ChangeFilter { text: text.to_string(), new: is_new, changed, deleted, chosen };
        self.look_again();
    }

    /// The repository of these rows, if it is still the one that is open: for a moment after a switch it is not, and a file of the same name there is another.
    fn here(&self) -> Option<Repo> {
        open::repo().filter(|repo| self.of.as_ref() == Some(&open::Spot::of(repo)))
    }

    fn marked_paths(&self) -> Vec<RepoPath> {
        self.marked.places(&self.listed).into_iter().map(|place| self.listed[place].clone()).collect()
    }

    fn row(&self, row: i32) -> Option<ChangeRow> {
        self.changes.as_ref()?.window(usize::try_from(row).ok()?, 1).pop()
    }

    fn choose(mut self: Pin<&mut Self>, row: i32, choice: i32) {
        let Ok(row) = usize::try_from(row) else { return };
        let all = Arc::clone(&self.listed);
        self.as_mut().rust_mut().marked.choose(&all, row, Choice::numbered(choice));
        self.draw();
    }

    fn choose_all(mut self: Pin<&mut Self>) {
        let all = Arc::clone(&self.listed);
        self.as_mut().rust_mut().marked.choose_all(&all);
        self.draw();
    }

    fn include(&self, row: i32, is_included: bool) {
        if let (Some(repo), Some(row)) = (self.here(), self.row(row)) {
            repo.choose(&self.with_selected(row.path), is_included);
        }
    }

    /// This file, and if it is selected, all that are.
    fn with_selected(&self, path: RepoPath) -> Vec<RepoPath> {
        if self.marked.has(&path) { self.marked_paths() } else { vec![path] }
    }

    fn toggle(&self, row: i32) {
        let (Some(repo), Some(row)) = (self.here(), self.row(row)) else { return };
        let is_included = row.tick != Tick::All;
        repo.choose(&self.with_selected(row.path), is_included);
    }

    fn include_all(&self, is_included: bool) {
        if let Some(repo) = self.here() {
            repo.choose_all(is_included);
        }
    }

    fn menu_opens(self: Pin<&mut Self>) {
        let rows = self.marked.places(&self.listed).into_iter().filter_map(|place| self.row(number(place))).collect();
        let mut menu = ForMenu::new(rows);
        if let Some(repo) = self.here() {
            let is_link = |path: &RepoPath| repo.path_of(path).is_some_and(|place| place.is_symlink());
            menu.look_for_links(is_link);
        }
        self.take_menu(menu);
    }

    fn take_menu(mut self: Pin<&mut Self>, menu: ForMenu) {
        {
            let mut object = self.as_mut().rust_mut();
            object.menu_count = number(menu.paths.len());
            object.folder = QString::from(&menu.folder);
            object.ending = QString::from(&menu.ending);
            (object.can_ignore, object.menu_can_open) = (menu.can_ignore, menu.can_open);
            object.menu_tick = menu.tick.map_or(0, box_state);
            object.can_keep_large = menu.can_keep_large;
            object.menu = menu;
        }
        self.shown_changed();
    }

    fn include_those(&self, is_included: bool) {
        if let Some(repo) = self.here() {
            repo.choose(&self.menu.paths, is_included);
        }
    }

    fn paths(&self, is_whole: bool) -> QString {
        self.here().map(|repo| QString::from(&changing::lines_of_paths(&repo, &self.menu.paths, is_whole))).unwrap_or_default()
    }

    fn keep_large(&self, what: &QString) {
        let what = if what.to_string() == "ending" { Ignore::Ending } else { Ignore::Files };
        if let Some(repo) = self.here() {
            changing::keep_large(repo, changing::ignored(&self.menu.paths, what), &self.menu.paths);
        }
    }

    fn discard(&self) {
        if let Some(repo) = self.here() {
            changing::discard(repo, self.menu.paths.clone());
        }
    }

    fn ignore(&self, what: &QString) {
        let what = match what.to_string().as_str() {
            "folder" => Ignore::Folder,
            "ending" => Ignore::Ending,
            _ => Ignore::Files,
        };
        let ignored = changing::ignored(&self.menu.paths, what);
        if let Some(repo) = self.here().filter(|_| !ignored.is_empty()) {
            doing::run_in(repo, Command::Ignore(ignored));
        }
    }

    fn open_outside(&self, program: &QString) {
        let program = match program.to_string().as_str() {
            "editor" => Outside::Editor,
            "folder" => Outside::Folder,
            _ => Outside::Usual,
        };
        if let (Some(repo), [path]) = (self.here(), self.menu.paths.as_slice()) {
            changing::open_outside(&repo, path, program);
        }
    }

    fn open_selected(&self) {
        if let (Some(repo), Some(path)) = (self.here(), self.marked.only()) {
            changing::open_outside(&repo, path, Outside::Editor);
        }
    }
}

impl cxx_qt::Initialize for qobject::ChangeList {
    fn initialize(mut self: Pin<&mut Self>) {
        self.as_mut().rust_mut().of = open::here();
        open::events().listen(self.qt_thread(), |object, event| {
            if let Event::Changed(id, Part::Status) = event
                && open::is_open(id)
            {
                object.look_again();
            }
        });
        desk::news().listen(self.qt_thread(), |mut object, news| {
            let of = open::here();
            if news == News::Repository && object.of != of {
                {
                    let mut object = object.as_mut().rust_mut();
                    (object.marked, object.of) = (Selected::default(), of);
                }
                // Those of the one before are not for this one.
                object.as_mut().take_menu(ForMenu::default());
                object.as_mut().take(None);
                object.look_again();
            }
        });
        self.look_again();
    }
}
