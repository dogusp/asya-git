//! `BranchChoices`: the branches that what is checked out can be compared with, under "Select branch to compare…".

use core::pin::Pin;

use asya_for_git_core::{Branches, Event, Part, Repo};
use asya_for_git_model::{FailureKind, ObjectId};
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
        #[qproperty(bool, local_only, READ, WRITE = set_local_only, NOTIFY = local_only_changed)]
        type BranchChoices = super::BranchChoicesRust;

        /// The choice of branches is another one.
        #[qsignal]
        fn local_only_changed(self: Pin<&mut BranchChoices>);

        /// Leaves out the branches that are only at a remote, or shows them.
        fn set_local_only(self: Pin<&mut BranchChoices>, is_on: bool);

        /// Those with this text in their names, at once.
        #[qinvokable]
        fn filter(self: Pin<&mut BranchChoices>, text: &QString);

        /// Compares with this branch: its role `reference`. Rows are no names, as the list can be another one by then. False if it is not there any more.
        #[qinvokable]
        fn choose(self: &BranchChoices, reference: &QString) -> bool;

        /// Cherry-picks commits to this branch: one a line, its id first, the oldest first. False if nothing was begun.
        #[qinvokable]
        fn cherry_pick(self: &BranchChoices, reference: &QString, commits: &QString) -> bool;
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

const ROLES: [&str; 4] = ["group", "name", "when", "reference"];

/// Behind [`qobject::BranchChoices`].
#[derive(Default)]
pub struct BranchChoicesRust {
    rows: Vec<BranchChoice>,
    /// Where the branches are. A dialog that is still open does nothing in another repository.
    repo: Option<Repo>,
    /// All of them, to be filtered without asking anybody.
    all: Branches,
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
        "reference" => text(&row.branch.reference.to_string()),
        _ => QVariant::default(),
    }
}

/// The ids at the beginning of each line. None if one of them is none.
pub(super) fn ids(text: &str) -> Option<Vec<ObjectId>> {
    text.lines().map(|line| ObjectId::parse(line.split(' ').next()?).ok()).collect()
}

/// The row of a branch. Two whose names are no Unicode can look alike; none of them is taken then.
fn named<'a>(rows: &'a [BranchChoice], reference: &str) -> Option<&'a BranchChoice> {
    let mut all = rows.iter().filter(|row| row.branch.reference.to_string() == reference);
    all.next().filter(|_| all.next().is_none())
}

impl qobject::BranchChoices {
    /// Where the branches are, if that is still what is open.
    fn here(&self) -> Option<Repo> {
        self.repo.clone().filter(open::is_here)
    }

    fn set_local_only(mut self: Pin<&mut Self>, is_on: bool) {
        if self.local_only == is_on {
            return;
        }
        self.as_mut().rust_mut().local_only = is_on;
        self.as_mut().show();
        self.local_only_changed();
    }

    fn cherry_pick(&self, reference: &QString, commits: &QString) -> bool {
        let branch = named(&self.rows, &reference.to_string()).and_then(|row| row.branch.local.clone());
        let (Some(branch), Some(commits), Some(repo)) = (branch, ids(&commits.to_string()), self.here()) else { return false };
        rewriting::cherry_pick_to(repo, commits, branch);
        true
    }

    /// Shows what fits of the branches that are known.
    fn show(self: Pin<&mut Self>) {
        let mut rows = history::choices(self.all.matching(&self.wanted));
        rows.retain(|row| row.branch.local.is_some() || !self.local_only);
        self.show_rows(&rows);
    }

    fn read(mut self: Pin<&mut Self>) {
        let Some(repo) = self.here() else { return };
        let thread = self.qt_thread();
        self.as_mut().rust_mut().asking.ask(thread, async move { repo.all_branches().await }, |mut object, answer| match answer {
            Ok(all) => {
                object.as_mut().rust_mut().all = all;
                object.show();
            }
            // Another repository was opened meanwhile.
            Err(failure) if failure.kind == FailureKind::Cancelled => {}
            Err(failure) => tracing::warn!(?failure.kind, "the branches could not be read"),
        });
    }

    /// Another repository or worktree may be open. Nothing of the one before stays.
    fn begin_again(mut self: Pin<&mut Self>) {
        let repo = open::repo();
        if self.repo.is_some() && self.here().is_some() {
            return;
        }
        {
            let mut this = self.as_mut().rust_mut();
            this.asking.forget();
            this.all = repo.as_ref().and_then(Repo::known_branches).unwrap_or_default();
            this.repo = repo;
        }
        self.as_mut().show();
        self.read();
    }

    fn filter(mut self: Pin<&mut Self>, text: &QString) {
        self.as_mut().rust_mut().wanted = text.to_string();
        self.show();
    }

    fn choose(&self, reference: &QString) -> bool {
        let (Some(BranchChoice { branch, .. }), Some(_)) = (named(&self.rows, &reference.to_string()), self.here()) else { return false };
        let other = Other { reference: branch.reference.clone(), name: branch.name.clone() };
        history::told().tell(&Told::Compare(Some(other)));
        true
    }
}

impl cxx_qt::Initialize for qobject::BranchChoices {
    fn initialize(self: Pin<&mut Self>) {
        desk::news().listen(self.qt_thread(), |object, news| {
            if news == News::Repository {
                object.begin_again();
            }
        });
        open::events().listen(self.qt_thread(), |object, event| {
            if matches!(event, Event::Changed(id, Part::Refs) if open::is_open(id)) {
                object.read();
            }
        });
        self.begin_again();
    }
}

#[cfg(test)]
mod tests {
    use asya_for_git_core::BranchRow;
    use asya_for_git_model::RefName;

    use super::*;

    fn row(name: &str) -> BranchChoice {
        let reference = RefName::new(format!("refs/heads/{name}")).unwrap();
        let branch = BranchRow {
            local: reference.branch(),
            reference,
            name: name.into(),
            tip: ObjectId::parse(&"a".repeat(40)).unwrap(),
            committed: std::time::UNIX_EPOCH,
            upstream: None,
            is_current: false,
            elsewhere: None,
            has_stash: false,
        };
        BranchChoice { group: "Other", branch }
    }

    #[test]
    fn a_branch_is_taken_by_its_name_wherever_its_row_is_by_then() {
        let name = |rows: &[BranchChoice]| named(rows, "refs/heads/bow").map(|row| row.branch.name.clone());
        assert_eq!(name(&[row("trunk"), row("bow")]).as_deref(), Some("bow"));
        assert_eq!(name(&[row("bow"), row("trunk")]).as_deref(), Some("bow"));
        assert_eq!(name(&[row("trunk")]), None, "one that is filtered out is not taken, nor another in its place");
        assert_eq!(name(&[row("bow"), row("bow")]), None, "two that look alike");
    }

    #[test]
    fn ids_are_taken_all_or_none() {
        let (first, second) = ("a".repeat(40), "b".repeat(40));
        assert_eq!(ids(&format!("{first} A longer bow\n{second}")).map(|all| all.len()), Some(2));
        assert_eq!(ids(&format!("{first}\n--all")), None);
    }
}
