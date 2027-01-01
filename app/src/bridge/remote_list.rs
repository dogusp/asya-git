//! `RemoteList`: the repositories of one account at its service, for the dialog that clones. They come page by page, and what is there already can
//! be used while the rest is still on its way.

use core::pin::Pin;
use std::sync::Arc;

use asya_for_git_core::{Page, PageMark};
use asya_for_git_model::{AccountId, Failure, FailureKind, RemoteRepository};
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QString, QVariant};

use super::{
    repository_finder::told,
    values::{list_model, text},
};
use crate::{
    adding::{self, Remote},
    asking::Asking,
    desk, open, signing,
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
        #[qproperty(bool, loading, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, problem, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, needs_sign_in, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, found, READ, NOTIFY = shown_changed)]
        #[qproperty(i32, left_out, READ, NOTIFY = shown_changed)]
        type RemoteList = super::RemoteListRust;

        /// Something beside the rows is another than before.
        #[qsignal]
        fn shown_changed(self: Pin<&mut RemoteList>);

        /// Shows the repositories of this account, asked for anew.
        #[qinvokable]
        fn load(self: Pin<&mut RemoteList>, account: &QString);

        /// Only those with this text in their name or owner.
        #[qinvokable]
        fn filter(self: Pin<&mut RemoteList>, text: &QString);
    }

    unsafe extern "RustQt" {
        #[inherit]
        #[cxx_name = "beginInsertRows"]
        unsafe fn begin_insert_rows(self: Pin<&mut RemoteList>, parent: &QModelIndex, first: i32, last: i32);

        #[inherit]
        #[cxx_name = "endInsertRows"]
        fn end_insert_rows(self: Pin<&mut RemoteList>);

        #[inherit]
        #[cxx_name = "beginRemoveRows"]
        unsafe fn begin_remove_rows(self: Pin<&mut RemoteList>, parent: &QModelIndex, first: i32, last: i32);

        #[inherit]
        #[cxx_name = "endRemoveRows"]
        fn end_remove_rows(self: Pin<&mut RemoteList>);

        #[inherit]
        #[cxx_name = "beginMoveRows"]
        unsafe fn begin_move_rows(
            self: Pin<&mut RemoteList>,
            from: &QModelIndex,
            first: i32,
            last: i32,
            to: &QModelIndex,
            before: i32,
        ) -> bool;

        #[inherit]
        #[cxx_name = "endMoveRows"]
        fn end_move_rows(self: Pin<&mut RemoteList>);

        #[inherit]
        #[cxx_name = "beginResetModel"]
        unsafe fn begin_reset_model(self: Pin<&mut RemoteList>);

        #[inherit]
        #[cxx_name = "endResetModel"]
        fn end_reset_model(self: Pin<&mut RemoteList>);

        #[inherit]
        fn index(self: &RemoteList, row: i32, column: i32, parent: &QModelIndex) -> QModelIndex;

        #[inherit]
        #[qsignal]
        #[cxx_name = "dataChanged"]
        fn data_changed(self: Pin<&mut RemoteList>, first: &QModelIndex, last: &QModelIndex, roles: &QVector_i32);
    }

    extern "RustQt" {
        #[qinvokable]
        #[cxx_override]
        fn data(self: &RemoteList, index: &QModelIndex, role: i32) -> QVariant;

        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "roleNames"]
        fn role_names(self: &RemoteList) -> QHash_i32_QByteArray;

        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "rowCount"]
        fn row_count(self: &RemoteList, parent: &QModelIndex) -> i32;
    }

    impl cxx_qt::Threading for RemoteList {}
}

const ROLES: [&str; 8] = ["owner", "name", "about", "address", "hidden", "fork", "archived", "spoken"];

/// Behind [`qobject::RemoteList`].
#[derive(Default)]
pub struct RemoteListRust {
    rows: Vec<Remote>,
    asking: Asking,
    account: Option<AccountId>,
    /// All that came so far, also what the filter hides.
    all: Arc<Vec<Remote>>,
    /// Filters and sorts them, which for thousands takes too long on Qt's thread.
    sorting: Asking,
    /// What the user filters by.
    text: String,
    loading: bool,
    problem: QString,
    /// The sign-in counts no longer.
    needs_sign_in: bool,
    /// How many are shown, in words.
    found: QString,
    /// So many more the service did not tell in full.
    left_out: i32,
}

list_model!(qobject::RemoteList, Remote, ROLES, cell);

fn cell(row: &Remote, role: &str) -> QVariant {
    match role {
        "owner" => text(&row.owner),
        "name" => text(&row.name),
        "about" => text(&row.about),
        "address" => text(&row.address),
        // "private" is a word of the language.
        "hidden" => QVariant::from(&row.is_private),
        "fork" => QVariant::from(&row.is_fork),
        "archived" => QVariant::from(&row.is_archived),
        "spoken" => text(&row.spoken()),
        _ => QVariant::default(),
    }
}

fn found(number: usize) -> String {
    match number {
        0 => "No repositories".into(),
        1 => "1 repository".into(),
        _ => format!("{number} repositories"),
    }
}

impl qobject::RemoteList {
    fn change(mut self: Pin<&mut Self>, change: impl FnOnce(&mut RemoteListRust)) {
        change(&mut self.as_mut().rust_mut());
        if self.all.is_empty() {
            // At once: those of another account must not stay for a moment.
            self.as_mut().rust_mut().sorting.forget();
            self.show(&[]);
            return;
        }
        self.as_mut().shown_changed();
        let (thread, all, text) = (self.qt_thread(), Arc::clone(&self.all), self.text.clone());
        let sort = async move { tokio::task::spawn_blocking(move || adding::shown(&all, &text)).await.unwrap_or_default() };
        self.rust_mut().sorting.ask(thread, sort, |object, rows| object.show(&rows));
    }

    fn show(mut self: Pin<&mut Self>, rows: &[Remote]) {
        self.as_mut().show_rows(rows);
        self.as_mut().rust_mut().found = QString::from(&found(rows.len()));
        self.shown_changed();
    }

    fn filter(self: Pin<&mut Self>, text: &QString) {
        let text = text.to_string();
        self.change(|object| object.text = text);
    }

    fn load(mut self: Pin<&mut Self>, account: &QString) {
        let state = desk::state();
        let account = signing::account(&account.to_string(), state.accounts().iter().map(|saved| &saved.account.id));
        let is_known = account.is_some();
        self.as_mut().change(|object| {
            object.asking.forget();
            object.account = account;
            object.all = Arc::default();
            object.loading = is_known;
            object.problem = QString::default();
            object.needs_sign_in = false;
            object.left_out = 0;
        });
        if is_known {
            self.ask(None);
        }
    }

    fn ask(self: Pin<&mut Self>, after: Option<PageMark>) {
        let (Some(core), Some(account)) = (open::core(), self.account.clone()) else { return };
        let thread = self.qt_thread();
        let question = async move { core.repositories_of(&account, after.as_ref()).await };
        self.rust_mut().asking.ask(thread, question, Self::take);
    }

    fn take(mut self: Pin<&mut Self>, answer: Result<Page<RemoteRepository>, Failure>) {
        match answer {
            Ok(Page { items, next, left_out }) => {
                self.as_mut().change(|object| {
                    Arc::make_mut(&mut object.all).extend(items.into_iter().map(Remote::from));
                    object.left_out = object.left_out.saturating_add(i32::try_from(left_out).unwrap_or(i32::MAX));
                    object.loading = next.is_some();
                });
                if next.is_some() {
                    self.ask(next);
                }
            }
            // What came before stays.
            Err(failure) => self.change(|object| {
                object.loading = false;
                object.needs_sign_in = matches!(failure.kind, FailureKind::SignIn(_));
                object.problem = QString::from(&told(&failure));
            }),
        }
    }
}
