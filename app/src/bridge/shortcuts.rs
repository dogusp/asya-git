//! `ShortcutList`: all keys that do something, for the window's shortcuts on Linux and Windows and for the list behind `F1`. The keys of text
//! fields are not in it, as the fields have them.
//!
//! It is also the pattern for every list model of the app.

use core::pin::Pin;

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QVariant;

use super::values::{list_model, text};
use crate::{
    commands::CommandId,
    desk::{self, News},
    rows::Row,
    system::System,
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
        type ShortcutList = super::ShortcutListRust;
    }

    unsafe extern "RustQt" {
        #[inherit]
        #[cxx_name = "beginInsertRows"]
        unsafe fn begin_insert_rows(self: Pin<&mut ShortcutList>, parent: &QModelIndex, first: i32, last: i32);

        #[inherit]
        #[cxx_name = "endInsertRows"]
        fn end_insert_rows(self: Pin<&mut ShortcutList>);

        #[inherit]
        #[cxx_name = "beginRemoveRows"]
        unsafe fn begin_remove_rows(self: Pin<&mut ShortcutList>, parent: &QModelIndex, first: i32, last: i32);

        #[inherit]
        #[cxx_name = "endRemoveRows"]
        fn end_remove_rows(self: Pin<&mut ShortcutList>);

        #[inherit]
        #[cxx_name = "beginMoveRows"]
        unsafe fn begin_move_rows(
            self: Pin<&mut ShortcutList>,
            from: &QModelIndex,
            first: i32,
            last: i32,
            to: &QModelIndex,
            before: i32,
        ) -> bool;

        #[inherit]
        #[cxx_name = "endMoveRows"]
        fn end_move_rows(self: Pin<&mut ShortcutList>);

        #[inherit]
        #[cxx_name = "beginResetModel"]
        unsafe fn begin_reset_model(self: Pin<&mut ShortcutList>);

        #[inherit]
        #[cxx_name = "endResetModel"]
        fn end_reset_model(self: Pin<&mut ShortcutList>);

        #[inherit]
        fn index(self: &ShortcutList, row: i32, column: i32, parent: &QModelIndex) -> QModelIndex;

        #[inherit]
        #[qsignal]
        #[cxx_name = "dataChanged"]
        fn data_changed(self: Pin<&mut ShortcutList>, first: &QModelIndex, last: &QModelIndex, roles: &QVector_i32);
    }

    extern "RustQt" {
        #[qinvokable]
        #[cxx_override]
        fn data(self: &ShortcutList, index: &QModelIndex, role: i32) -> QVariant;

        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "roleNames"]
        fn role_names(self: &ShortcutList) -> QHash_i32_QByteArray;

        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "rowCount"]
        fn row_count(self: &ShortcutList, parent: &QModelIndex) -> i32;
    }

    impl cxx_qt::Threading for ShortcutList {}
    impl cxx_qt::Initialize for ShortcutList {}
}

const ROLES: [&str; 6] = ["command", "menu", "title", "keys", "also", "usable"];

/// Behind [`qobject::ShortcutList`].
#[derive(Default)]
pub struct ShortcutListRust {
    rows: Vec<Keys>,
}

/// The keys of a command.
#[derive(Clone, PartialEq, Eq)]
struct Keys {
    id: CommandId,
    title: &'static str,
    is_on: bool,
}

impl Row for Keys {
    type Key = CommandId;

    fn key(&self) -> CommandId {
        self.id
    }
}

list_model!(qobject::ShortcutList, Keys, ROLES, cell);

fn cell(row: &Keys, role: &str) -> QVariant {
    let command = row.id.command();
    match role {
        "command" => text(command.name),
        "menu" => text(command.menu.name()),
        "title" => text(row.title),
        "keys" => text(command.keys(System::HERE)),
        // Other keys that do it too; empty for none.
        "also" => text(command.all_keys(System::HERE).nth(1).unwrap_or_default()),
        "usable" => QVariant::from(&row.is_on),
        _ => QVariant::default(),
    }
}

fn all() -> Vec<Keys> {
    desk::with_commands(|table| {
        let with_keys = CommandId::ALL.iter().filter(|id| !id.belongs_to_fields() && !id.command().keys(System::HERE).is_empty());
        with_keys
            .map(|id| {
                let shown = table.shown(*id, System::HERE);
                // "Update from" alone says nothing, and the name behind it is of no interest here.
                let title = if shown.subject.is_empty() { shown.text } else { id.command().title(System::HERE) };
                Keys { id: *id, title, is_on: shown.is_on }
            })
            .collect()
    })
}

impl cxx_qt::Initialize for qobject::ShortcutList {
    fn initialize(self: Pin<&mut Self>) {
        desk::news().listen(self.qt_thread(), |object, news| {
            if news == News::Commands {
                object.show_rows(&all());
            }
        });
        self.show_rows(&all());
    }
}
