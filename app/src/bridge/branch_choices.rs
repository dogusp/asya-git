//! `BranchChoices`: the branches that what is checked out can be compared with, under "Select branch to compare…".

use core::pin::Pin;

use asya_for_git_core::{Event, Part};
use asya_for_git_model::ObjectId;
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QString, QVariant};

use super::{
    commit_list::when,
    values::{list_model, text},
};
use crate::{
    asking::Asking,
    desk::{self, News},
    history::{self, BranchChoice, Other, Told, rewriting},
    open,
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
        #[qproperty(bool, local_only)]
        type BranchChoices = super::BranchChoicesRust;

        /// Those with this text in their names.
        #[qinvokable]
        fn filter(self: Pin<&mut BranchChoices>, text: &QString);

        /// Compares with the branch of a row.
        #[qinvokable]
        fn choose(self: &BranchChoices, row: i32);

        /// Cherry-picks commits to the branch of a row: their ids, one a line, the oldest first.
        #[qinvokable]
        fn cherry_pick(self: &BranchChoices, row: i32, commits: &QString);
    }

    unsafe extern "RustQt" {
        #[inherit]
        #[cxx_name = "beginInsertRows"]
        unsafe fn begin_insert_rows(self: Pin<&mut BranchChoices>, parent: &QModelIndex, first: i32, last: i32);

        #[inherit]
        #[cxx_name = "endInsertRows"]
        fn end_insert_rows(self: Pin<&mut BranchChoices>);

        #[inherit]
        #[cxx_name = "beginRemoveRows"]
        unsafe fn begin_remove_rows(self: Pin<&mut BranchChoices>, parent: &QModelIndex, first: i32, last: i32);

        #[inherit]
        #[cxx_name = "endRemoveRows"]
        fn end_remove_rows(self: Pin<&mut BranchChoices>);

        #[inherit]
        #[cxx_name = "beginMoveRows"]
        unsafe fn begin_move_rows(
            self: Pin<&mut BranchChoices>,
            from: &QModelIndex,
            first: i32,
            last: i32,
            to: &QModelIndex,
            before: i32,
        ) -> bool;

        #[inherit]
        #[cxx_name = "endMoveRows"]
        fn end_move_rows(self: Pin<&mut BranchChoices>);

        #[inherit]
        #[cxx_name = "beginResetModel"]
        unsafe fn begin_reset_model(self: Pin<&mut BranchChoices>);

        #[inherit]
        #[cxx_name = "endResetModel"]
        fn end_reset_model(self: Pin<&mut BranchChoices>);

        #[inherit]
        fn index(self: &BranchChoices, row: i32, column: i32, parent: &QModelIndex) -> QModelIndex;

        #[inherit]
        #[qsignal]
        #[cxx_name = "dataChanged"]
        fn data_changed(self: Pin<&mut BranchChoices>, first: &QModelIndex, last: &QModelIndex, roles: &QVector_i32);
    }

    extern "RustQt" {
        #[qinvokable]
        #[cxx_override]
        fn data(self: &BranchChoices, index: &QModelIndex, role: i32) -> QVariant;

        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "roleNames"]
        fn role_names(self: &BranchChoices) -> QHash_i32_QByteArray;

        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "rowCount"]
        fn row_count(self: &BranchChoices, parent: &QModelIndex) -> i32;
    }

    impl cxx_qt::Threading for BranchChoices {}
    impl cxx_qt::Initialize for BranchChoices {}
}

const ROLES: [&str; 3] = ["group", "name", "when"];

/// Behind [`qobject::BranchChoices`].
#[derive(Default)]
pub struct BranchChoicesRust {
    rows: Vec<BranchChoice>,
    wanted: String,
    /// Without those that are only at a remote.
    local_only: bool,
    asking: Asking,
}

list_model!(qobject::BranchChoices, BranchChoice, ROLES, cell);

fn cell(row: &BranchChoice, role: &str) -> QVariant {
    match role {
        "group" => text(row.group),
        "name" => text(&row.branch.name),
        "when" => text(&when(row.branch.committed)),
        _ => QVariant::default(),
    }
}

impl qobject::BranchChoices {
    fn cherry_pick(&self, row: i32, commits: &QString) {
        let branch = usize::try_from(row).ok().and_then(|row| self.rows.get(row)).and_then(|row| row.branch.local.clone());
        let commits: Option<Vec<_>> = commits.to_string().lines().map(|id| ObjectId::parse(id).ok()).collect();
        if let (Some(branch), Some(commits), Some(repo)) = (branch, commits, open::repo()) {
            rewriting::cherry_pick_to(repo, commits, branch);
        }
    }

    fn read(mut self: Pin<&mut Self>) {
        let Some(repo) = open::repo() else {
            self.as_mut().rust_mut().asking.forget();
            self.show_rows(&[]);
            return;
        };
        let (thread, wanted) = (self.qt_thread(), self.wanted.clone());
        self.as_mut().rust_mut().asking.ask(thread, async move { repo.branches(&wanted).await }, |object, answer| match answer {
            Ok(list) => {
                let mut rows = history::choices(list);
                rows.retain(|row| row.branch.local.is_some() || !object.local_only);
                object.show_rows(&rows);
            }
            Err(failure) => tracing::warn!(?failure.kind, "the branches could not be read"),
        });
    }

    fn filter(mut self: Pin<&mut Self>, text: &QString) {
        self.as_mut().rust_mut().wanted = text.to_string();
        self.read();
    }

    fn choose(&self, row: i32) {
        if let Some(BranchChoice { branch, .. }) = usize::try_from(row).ok().and_then(|row| self.rows.get(row)) {
            let other = Other { reference: branch.reference.clone(), name: branch.name.clone() };
            history::told().tell(&Told::Compare(Some(other)));
        }
    }
}

impl cxx_qt::Initialize for qobject::BranchChoices {
    fn initialize(self: Pin<&mut Self>) {
        desk::news().listen(self.qt_thread(), |object, news| {
            if news == News::Repository {
                object.read();
            }
        });
        open::events().listen(self.qt_thread(), |object, event| {
            if matches!(event, Event::Changed(id, Part::Refs) if open::is_open(id)) {
                object.read();
            }
        });
        self.read();
    }
}
