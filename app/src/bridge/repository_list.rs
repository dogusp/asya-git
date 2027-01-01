//! `RepositoryList`: the list of repositories in the foldout of the toolbar (docs/DESIGN.md §4).

use core::pin::Pin;

use asya_for_git_core::Event;
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QString, QVariant};

use super::values::{list_model, text};
use crate::{
    desk::{self, News},
    listed::{self, Row},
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
        #[qproperty(QString, found, READ, NOTIFY)]
        #[qproperty(bool, filtered, READ, NOTIFY = found_changed)]
        #[qproperty(i32, first, READ, NOTIFY = found_changed)]
        type RepositoryList = super::RepositoryListRust;

        /// Only those with this text in their name or owner.
        #[qinvokable]
        fn filter(self: Pin<&mut RepositoryList>, text: &QString);

        /// The next row from `from` whose name starts with these letters, or -1.
        #[qinvokable]
        fn starting_with(self: &RepositoryList, letters: &QString, from: i32) -> i32;
    }

    unsafe extern "RustQt" {
        #[inherit]
        #[cxx_name = "beginInsertRows"]
        unsafe fn begin_insert_rows(self: Pin<&mut RepositoryList>, parent: &QModelIndex, first: i32, last: i32);

        #[inherit]
        #[cxx_name = "endInsertRows"]
        fn end_insert_rows(self: Pin<&mut RepositoryList>);

        #[inherit]
        #[cxx_name = "beginRemoveRows"]
        unsafe fn begin_remove_rows(self: Pin<&mut RepositoryList>, parent: &QModelIndex, first: i32, last: i32);

        #[inherit]
        #[cxx_name = "endRemoveRows"]
        fn end_remove_rows(self: Pin<&mut RepositoryList>);

        #[inherit]
        #[cxx_name = "beginMoveRows"]
        unsafe fn begin_move_rows(
            self: Pin<&mut RepositoryList>,
            from: &QModelIndex,
            first: i32,
            last: i32,
            to: &QModelIndex,
            before: i32,
        ) -> bool;

        #[inherit]
        #[cxx_name = "endMoveRows"]
        fn end_move_rows(self: Pin<&mut RepositoryList>);

        #[inherit]
        #[cxx_name = "beginResetModel"]
        unsafe fn begin_reset_model(self: Pin<&mut RepositoryList>);

        #[inherit]
        #[cxx_name = "endResetModel"]
        fn end_reset_model(self: Pin<&mut RepositoryList>);

        #[inherit]
        fn index(self: &RepositoryList, row: i32, column: i32, parent: &QModelIndex) -> QModelIndex;

        #[inherit]
        #[qsignal]
        #[cxx_name = "dataChanged"]
        fn data_changed(self: Pin<&mut RepositoryList>, first: &QModelIndex, last: &QModelIndex, roles: &QVector_i32);
    }

    extern "RustQt" {
        #[qinvokable]
        #[cxx_override]
        fn data(self: &RepositoryList, index: &QModelIndex, role: i32) -> QVariant;

        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "roleNames"]
        fn role_names(self: &RepositoryList) -> QHash_i32_QByteArray;

        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "rowCount"]
        fn row_count(self: &RepositoryList, parent: &QModelIndex) -> i32;
    }

    impl cxx_qt::Threading for RepositoryList {}
    impl cxx_qt::Initialize for RepositoryList {}
}

const ROLES: [&str; 11] = ["key", "group", "name", "folder", "missing", "opened", "address", "changed", "ahead", "behind", "spoken"];

/// Behind [`qobject::RepositoryList`].
#[derive(Default)]
pub struct RepositoryListRust {
    rows: Vec<Row>,
    /// What the user filters by.
    text: String,
    /// How many there are, in words.
    found: QString,
    filtered: bool,
    /// Where the keyboard starts, or -1.
    first: i32,
}

list_model!(qobject::RepositoryList, Row, ROLES, cell);

fn cell(row: &Row, role: &str) -> QVariant {
    let marks = row.repository.marks.unwrap_or_default();
    let number = |number: u32| QVariant::from(&i32::try_from(number).unwrap_or(i32::MAX));
    match role {
        "key" => text(&row.repository.id.0.to_string()),
        "group" => text(&row.group),
        "name" => text(&row.repository.name),
        "folder" => text(&row.repository.folder.to_string_lossy()),
        "missing" => QVariant::from(&row.repository.is_missing),
        "opened" => QVariant::from(&row.is_open),
        // From where it can be cloned again. Empty if nobody knows.
        "address" => text(&row.repository.remote.as_ref().map(ToString::to_string).unwrap_or_default()),
        "changed" => QVariant::from(&marks.has_changes),
        "ahead" => number(marks.ahead),
        "behind" => number(marks.behind),
        "spoken" => text(&row.spoken()),
        _ => QVariant::default(),
    }
}

/// The next of `names` after `from` that starts with `letters`; with more than one letter the one at `from` may stay.
#[allow(clippy::needless_pass_by_value, reason = "an iterator is used up")]
fn next<'a>(names: impl ExactSizeIterator<Item = &'a str> + Clone, letters: &str, from: Option<usize>) -> Option<usize> {
    let letters = letters.to_lowercase();
    let count = names.len();
    let start = match from {
        Some(from) if letters.chars().count() > 1 => from,
        Some(from) => from + 1,
        None => 0,
    };
    let starts = |name: &str| name.to_lowercase().starts_with(&letters);
    let places = || names.clone().enumerate().filter(|(_, name)| starts(name)).map(|(place, _)| place);
    if letters.is_empty() || count == 0 { None } else { places().find(|place| *place >= start).or_else(|| places().next()) }
}

impl cxx_qt::Initialize for qobject::RepositoryList {
    fn initialize(self: Pin<&mut Self>) {
        open::events().listen(self.qt_thread(), |object, event| {
            if event == Event::List {
                object.look_again();
            }
        });
        desk::news().listen(self.qt_thread(), |object, news| {
            if news == News::Repository {
                object.look_again();
            }
        });
        // It is made when the foldout opens: the time to see what is another than before.
        open::look_at_all();
        self.look_again();
    }
}

impl qobject::RepositoryList {
    fn look_again(mut self: Pin<&mut Self>) {
        let Some(core) = open::core() else { return };
        let rows = listed::rows(core.repositories(&self.text), open::repo().map(|repo| repo.id()));
        self.as_mut().show_rows(&rows);
        let found = QString::from(&listed::found(&rows));
        let first = listed::first(&rows).and_then(|row| i32::try_from(row).ok()).unwrap_or(-1);
        let filtered = !self.text.trim().is_empty();
        if (found != self.found) || first != self.first || filtered != self.filtered {
            {
                let mut object = self.as_mut().rust_mut();
                (object.found, object.first, object.filtered) = (found, first, filtered);
            }
            self.found_changed();
        }
    }

    fn filter(mut self: Pin<&mut Self>, text: &QString) {
        self.as_mut().rust_mut().text = text.to_string();
        self.look_again();
    }

    fn starting_with(&self, letters: &QString, from: i32) -> i32 {
        let names = self.rows.iter().map(|row| row.repository.name.as_str());
        next(names, &letters.to_string(), usize::try_from(from).ok()).and_then(|row| i32::try_from(row).ok()).unwrap_or(-1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_go_from_one_to_the_next_and_around() {
        let names = ["anchor", "Bow", "bell", "mast"];
        let next = |letters, from| next(names.iter().copied(), letters, from);
        assert_eq!([next("b", None), next("b", Some(1)), next("b", Some(2))], [Some(1), Some(2), Some(1)]);
        assert_eq!(next("be", Some(2)), Some(2), "more letters stay where they are right");
        assert_eq!([next("x", None), next("", Some(0))], [None, None]);
    }
}
