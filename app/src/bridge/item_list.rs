//! `ItemList`: a short list of the open repository: its branches, pull requests, worktrees or conflicts. What the rows are and what they do is in
//! `items.rs`.

use core::pin::Pin;
use std::path::PathBuf;

use asya_for_git_core::{Event, Part, Repo};
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QString, QVariant};
use tokio_util::sync::CancellationToken;

use super::{
    branch_choices::ids,
    repository_finder::told,
    values::{list_model, text},
};
use crate::{
    adding,
    asking::{self, Asking},
    desk::{self, News},
    items::{self, Item, Of, Thing},
    kept,
    open::{self, Spot},
    shown,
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
        #[qproperty(QString, found, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, filtered, READ, NOTIFY = shown_changed)]
        #[qproperty(i32, first, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, loading, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, partial, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, problem, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, needs_sign_in, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, has_failed, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, saving, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, saved, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, unsaved, READ, NOTIFY = shown_changed)]
        type ItemList = super::ItemListRust;

        /// Something of it is another than before.
        #[qsignal]
        fn shown_changed(self: Pin<&mut ItemList>);

        /// Shows "branches", "pulls", "worktrees", "conflicts", "checks", "operations" or "kept"; the same again reads them again. `subject` is for checks: the id of a
        /// commit or the full name of a branch, and nothing for what is checked out. For what was kept it is the key of the operation.
        #[qinvokable]
        fn load(self: Pin<&mut ItemList>, what: &QString, subject: &QString);

        /// Runs all checks again that failed and can.
        #[qinvokable]
        fn run_failed_again(self: &ItemList);

        /// Those with this text in them.
        #[qinvokable]
        fn filter(self: Pin<&mut ItemList>, text: &QString);

        /// Does with a row what its menu says; "open" is what a click does.
        #[qinvokable]
        fn act(self: &ItemList, key: &QString, verb: &QString);

        /// Cherry-picks commits to the branch they were dropped on: one a line, its id first, the oldest first.
        #[qinvokable]
        fn cherry_pick(self: &ItemList, key: &QString, commits: &QString);

        /// Writes a file that was kept into this folder, under a name that is free there.
        #[qinvokable]
        fn save(self: Pin<&mut ItemList>, key: &QString, folder: &QString);

        /// Stops that. Nothing of the copy stays.
        #[qinvokable]
        fn stop_saving(self: &ItemList);

        /// The place of a row. -1 if it is not shown.
        #[qinvokable]
        fn place_of(self: &ItemList, key: &QString) -> i32;

        /// The user signs in at the server of this repository.
        #[qinvokable]
        fn sign_in(self: &ItemList);
    }

    unsafe extern "RustQt" {
        #[inherit]
        #[cxx_name = "beginInsertRows"]
        unsafe fn begin_insert_rows(self: Pin<&mut ItemList>, parent: &QModelIndex, first: i32, last: i32);

        #[inherit]
        #[cxx_name = "endInsertRows"]
        fn end_insert_rows(self: Pin<&mut ItemList>);

        #[inherit]
        #[cxx_name = "beginRemoveRows"]
        unsafe fn begin_remove_rows(self: Pin<&mut ItemList>, parent: &QModelIndex, first: i32, last: i32);

        #[inherit]
        #[cxx_name = "endRemoveRows"]
        fn end_remove_rows(self: Pin<&mut ItemList>);

        #[inherit]
        #[cxx_name = "beginMoveRows"]
        unsafe fn begin_move_rows(
            self: Pin<&mut ItemList>,
            from: &QModelIndex,
            first: i32,
            last: i32,
            to: &QModelIndex,
            before: i32,
        ) -> bool;

        #[inherit]
        #[cxx_name = "endMoveRows"]
        fn end_move_rows(self: Pin<&mut ItemList>);

        #[inherit]
        #[cxx_name = "beginResetModel"]
        unsafe fn begin_reset_model(self: Pin<&mut ItemList>);

        #[inherit]
        #[cxx_name = "endResetModel"]
        fn end_reset_model(self: Pin<&mut ItemList>);

        #[inherit]
        fn index(self: &ItemList, row: i32, column: i32, parent: &QModelIndex) -> QModelIndex;

        #[inherit]
        #[qsignal]
        #[cxx_name = "dataChanged"]
        fn data_changed(self: Pin<&mut ItemList>, first: &QModelIndex, last: &QModelIndex, roles: &QVector_i32);
    }

    extern "RustQt" {
        #[qinvokable]
        #[cxx_override]
        fn data(self: &ItemList, index: &QModelIndex, role: i32) -> QVariant;

        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "roleNames"]
        fn role_names(self: &ItemList) -> QHash_i32_QByteArray;

        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "rowCount"]
        fn row_count(self: &ItemList, parent: &QModelIndex) -> i32;
    }

    impl cxx_qt::Threading for ItemList {}
    impl cxx_qt::Initialize for ItemList {}
}

const ROLES: [&str; 10] = ["key", "group", "name", "note", "glyph", "here", "ahead", "behind", "traits", "spoken"];

/// Behind [`qobject::ItemList`].
#[derive(Default)]
#[allow(clippy::struct_excessive_bools, reason = "each is a state of its own that the interface asks for")]
pub struct ItemListRust {
    rows: Vec<Item>,
    /// Where the rows are from. They are acted on there and nowhere else.
    repo: Option<Repo>,
    all: Vec<Item>,
    /// None until it was told what to show.
    of: Option<Of>,
    wanted: String,
    asking: Asking,
    /// "3 branches", for a screen reader.
    found: QString,
    filtered: bool,
    /// Where the keyboard begins: what is checked out, or the first match. -1 for none.
    first: i32,
    loading: bool,
    /// There are more than those.
    partial: bool,
    problem: QString,
    needs_sign_in: bool,
    /// Some checks failed and can run again.
    has_failed: bool,
    /// A copy is being written; where the last one is; why there is none.
    saving: bool,
    stop: Option<CancellationToken>,
    saved: QString,
    unsaved: QString,
    subject: String,
}

list_model!(qobject::ItemList, Item, ROLES, cell);

fn cell(row: &Item, role: &str) -> QVariant {
    let number = |number: u32| QVariant::from(&i32::try_from(number).unwrap_or(i32::MAX));
    match role {
        "key" => text(&row.id()),
        "group" => text(row.group),
        "name" => text(&row.name),
        "note" => text(&row.note),
        "glyph" => text(row.glyph),
        "here" => QVariant::from(&row.is_current),
        "ahead" => number(row.ahead),
        "behind" => number(row.behind),
        "traits" => text(&row.traits.join(" ")),
        "spoken" => text(&row.spoken()),
        _ => QVariant::default(),
    }
}

impl qobject::ItemList {
    fn load(mut self: Pin<&mut Self>, what: &QString, subject: &QString) {
        let (of, subject) = (Of::named(&what.to_string()), subject.to_string());
        if self.of != Some(of) || self.subject != subject {
            let mut object = self.as_mut().rust_mut();
            object.of = Some(of);
            object.subject = subject;
            object.all.clear();
            object.partial = false;
            object.saved = QString::default();
            object.unsaved = QString::default();
        }
        self.read();
    }

    fn run_failed_again(&self) {
        if let Some(repo) = self.repo.clone().filter(open::is_here) {
            items::run_failed_again(repo, &self.all);
        }
    }

    fn read(mut self: Pin<&mut Self>) {
        let Some(of) = self.of else { return };
        let repo = open::repo();
        let known = repo.as_ref().and_then(|repo| items::known(of, repo));
        {
            let mut object = self.as_mut().rust_mut();
            // Another repository or worktree: nothing of the one before may be seen or acted on.
            if object.repo.as_ref().map(Spot::of) != repo.as_ref().map(Spot::of) {
                object.all.clear();
                object.partial = false;
            }
            object.repo.clone_from(&repo);
            object.problem = QString::default();
            object.needs_sign_in = false;
            object.loading = repo.is_some();
            if let Some(known) = known {
                object.all = known;
            }
        }
        self.as_mut().show();
        let Some(repo) = repo else { return self.rust_mut().asking.forget() };
        let (thread, subject) = (self.qt_thread(), self.subject.clone());
        self.rust_mut().asking.ask(thread, items::read(of, repo, subject), |mut object, answer| {
            let mut this = object.as_mut().rust_mut();
            this.loading = false;
            // After a failure the user says when.
            let mut again = None;
            match answer {
                Ok((rows, is_partial)) => {
                    again = items::asks_again_after(&rows);
                    (this.all, this.partial) = (rows, is_partial);
                }
                Err(failure) => {
                    this.needs_sign_in = items::needs_sign_in(&failure);
                    this.problem = QString::from(&told(&failure));
                }
            }
            object.as_mut().show();
            if let Some(pause) = again {
                let thread = object.qt_thread();
                object.rust_mut().asking.ask(thread, async move { tokio::time::sleep(pause).await }, |object, ()| object.read());
            }
        });
    }

    fn show(mut self: Pin<&mut Self>) {
        let rows = items::filtered(&self.all, &self.wanted);
        self.as_mut().show_rows(&rows);
        let mut object = self.as_mut().rust_mut();
        object.has_failed = items::can_run_failed(&object.all);
        object.filtered = !object.wanted.trim().is_empty();
        object.found = QString::from(&object.of.unwrap_or_default().count(rows.len()));
        let current = if object.filtered { None } else { rows.iter().position(|row| row.is_current) };
        object.first = if rows.is_empty() { -1 } else { current.and_then(|row| i32::try_from(row).ok()).unwrap_or(0) };
        self.shown_changed();
    }

    fn filter(mut self: Pin<&mut Self>, text: &QString) {
        self.as_mut().rust_mut().wanted = text.to_string();
        self.show();
    }

    fn act(&self, key: &QString, verb: &QString) {
        let Some(repo) = self.repo.clone().filter(open::is_here) else { return };
        if let Some(item) = items::find(&self.rows, &key.to_string()) {
            items::act(repo, item, &verb.to_string());
        }
    }

    fn cherry_pick(&self, key: &QString, commits: &QString) {
        let Some(repo) = self.repo.clone().filter(open::is_here) else { return };
        let Some(commits) = ids(&commits.to_string()).filter(|commits| !commits.is_empty()) else { return };
        if let Some(item) = items::find(&self.rows, &key.to_string()) {
            items::cherry_pick(repo, item, commits);
        }
    }

    fn save(mut self: Pin<&mut Self>, key: &QString, folder: &QString) {
        let Some(repo) = self.repo.clone().filter(|repo| !self.saving && open::is_here(repo)) else { return };
        let Some(Thing::KeptFile(file)) = items::find(&self.rows, &key.to_string()).map(|item| item.thing.clone()) else { return };
        let (folder, problem) = match adding::folder(&folder.to_string()) {
            Ok(folder) => (Some(folder), String::new()),
            Err(problem) => (None, problem),
        };
        {
            let mut object = self.as_mut().rust_mut();
            object.saving = folder.is_some();
            object.saved = QString::default();
            object.unsaved = QString::from(&problem);
        }
        self.as_mut().shown_changed();
        let Some(folder) = folder else { return };
        let ours = CancellationToken::new();
        self.as_mut().rust_mut().stop = Some(ours.clone());
        // Dropping it stops it: by the button here, or because the window closes.
        let work = move |stop: CancellationToken| async move {
            tokio::select! {
                answer = kept::save(repo, *file, folder) => Some(answer),
                () = ours.cancelled() => None,
                () = stop.cancelled() => None,
            }
        };
        asking::work("Saving a copy", self.qt_thread(), work, |mut object, answer: Option<Result<PathBuf, String>>| {
            {
                let mut this = object.as_mut().rust_mut();
                this.saving = false;
                this.stop = None;
                match answer {
                    // What was stopped is no problem.
                    None => {}
                    Some(Ok(place)) => this.saved = QString::from(&format!("Saved as {}.", shown::line(&place.display().to_string()))),
                    Some(Err(problem)) => this.unsaved = QString::from(&problem),
                }
            }
            object.shown_changed();
        });
    }

    fn stop_saving(&self) {
        if let Some(stop) = &self.stop {
            stop.cancel();
        }
    }

    fn place_of(&self, key: &QString) -> i32 {
        let key = key.to_string();
        self.rows.iter().position(|row| row.id() == key).and_then(|row| i32::try_from(row).ok()).unwrap_or(-1)
    }

    fn sign_in(&self) {
        items::sign_in();
    }
}

impl cxx_qt::Initialize for qobject::ItemList {
    fn initialize(mut self: Pin<&mut Self>) {
        self.as_mut().rust_mut().first = -1;
        desk::news().listen(self.qt_thread(), |object, news| {
            if news == News::Repository {
                object.read();
            }
        });
        open::events().listen(self.qt_thread(), |object, event| {
            let Event::Changed(id, part) = event else { return };
            let is_about = match object.of {
                Some(Of::Branches | Of::Worktrees) => part == Part::Refs,
                Some(Of::Conflicts) => part == Part::Status,
                Some(Of::Pulls) => part == Part::Service,
                Some(Of::Operations | Of::Kept) => matches!(part, Part::Refs | Part::Status),
                Some(Of::Checks) => matches!(part, Part::Service | Part::Refs),
                None => false,
            };
            if is_about && open::is_open(id) {
                object.read();
            }
        });
    }
}
