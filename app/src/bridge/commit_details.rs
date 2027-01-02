//! `CommitDetails`: the commit that is chosen in the list, or several of them, and its files. The file that is current is what the diff beside it
//! shows.

use core::pin::Pin;

use asya_for_git_core::{Compared, FileChange, Repo, Wanted};
use asya_for_git_model::{ChangeKind, Failure, ObjectId, Revision, SignatureState};
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QString, QStringList, QVariant};

use super::{
    commit_list::{milliseconds, when},
    values::{list_model, text, texts},
};
use crate::{
    asking::Asking,
    diff::{self, Spot, Target},
    doing,
    history::{self, Chosen, Told},
    open, pictures,
    rows::Row,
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
        include!("cxx-qt-lib/qstringlist.h");
        /// Texts.
        type QStringList = cxx_qt_lib::QStringList;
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
        #[qproperty(QString, state, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, summary, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, body, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, person, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, email, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, picture, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, committer, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, co_authors, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, when, READ, NOTIFY = shown_changed)]
        #[qproperty(f64, time, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, commit_id, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, short_id, READ, NOTIFY = shown_changed)]
        #[qproperty(QStringList, tags, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, signature, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, signature_warns, READ, NOTIFY = shown_changed)]
        #[qproperty(i32, files, READ, NOTIFY = shown_changed)]
        #[qproperty(i32, added, READ, NOTIFY = shown_changed)]
        #[qproperty(i32, removed, READ, NOTIFY = shown_changed)]
        #[qproperty(i32, current, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, text, READ, NOTIFY = shown_changed)]
        type CommitDetails = super::CommitDetailsRust;

        /// Something of it is another than before.
        #[qsignal]
        fn shown_changed(self: Pin<&mut CommitDetails>);

        /// Shows the diff of a file.
        #[qinvokable]
        fn choose(self: Pin<&mut CommitDetails>, row: i32);

        /// A minute went by: "4 minutes ago" is another time now.
        #[qinvokable]
        fn tick(self: Pin<&mut CommitDetails>);
    }

    unsafe extern "RustQt" {
        #[inherit]
        #[cxx_name = "beginInsertRows"]
        unsafe fn begin_insert_rows(self: Pin<&mut CommitDetails>, parent: &QModelIndex, first: i32, last: i32);

        #[inherit]
        #[cxx_name = "endInsertRows"]
        fn end_insert_rows(self: Pin<&mut CommitDetails>);

        #[inherit]
        #[cxx_name = "beginRemoveRows"]
        unsafe fn begin_remove_rows(self: Pin<&mut CommitDetails>, parent: &QModelIndex, first: i32, last: i32);

        #[inherit]
        #[cxx_name = "endRemoveRows"]
        fn end_remove_rows(self: Pin<&mut CommitDetails>);

        #[inherit]
        #[cxx_name = "beginMoveRows"]
        unsafe fn begin_move_rows(
            self: Pin<&mut CommitDetails>,
            from: &QModelIndex,
            first: i32,
            last: i32,
            to: &QModelIndex,
            before: i32,
        ) -> bool;

        #[inherit]
        #[cxx_name = "endMoveRows"]
        fn end_move_rows(self: Pin<&mut CommitDetails>);

        #[inherit]
        #[cxx_name = "beginResetModel"]
        unsafe fn begin_reset_model(self: Pin<&mut CommitDetails>);

        #[inherit]
        #[cxx_name = "endResetModel"]
        fn end_reset_model(self: Pin<&mut CommitDetails>);

        #[inherit]
        fn index(self: &CommitDetails, row: i32, column: i32, parent: &QModelIndex) -> QModelIndex;

        #[inherit]
        #[qsignal]
        #[cxx_name = "dataChanged"]
        fn data_changed(self: Pin<&mut CommitDetails>, first: &QModelIndex, last: &QModelIndex, roles: &QVector_i32);
    }

    extern "RustQt" {
        #[qinvokable]
        #[cxx_override]
        fn data(self: &CommitDetails, index: &QModelIndex, role: i32) -> QVariant;

        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "roleNames"]
        fn role_names(self: &CommitDetails) -> QHash_i32_QByteArray;

        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "rowCount"]
        fn row_count(self: &CommitDetails, parent: &QModelIndex) -> i32;
    }

    impl cxx_qt::Threading for CommitDetails {}
    impl cxx_qt::Initialize for CommitDetails {}
}

/// Of a list of files.
pub(super) const ROLES: [&str; 6] = ["folder", "name", "change", "added", "removed", "spoken"];

/// Behind [`qobject::CommitDetails`].
#[derive(Default)]
pub struct CommitDetailsRust {
    /// "nothing", "one", "several", "apart" or "failed".
    state: QString,
    summary: QString,
    body: QString,
    person: QString,
    email: QString,
    picture: QString,
    /// Who put it into the history, if that was somebody else.
    committer: QString,
    co_authors: QString,
    when: QString,
    time: f64,
    commit_id: QString,
    short_id: QString,
    tags: QStringList,
    signature: QString,
    signature_warns: bool,
    /// How many; -1 until that is known.
    files: i32,
    added: i32,
    removed: i32,
    current: i32,
    text: QString,
    chosen: Option<Chosen>,
    rows: Vec<FileRow>,
    reading: Asking,
    checking: Asking,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FileRow(pub(super) FileChange);

impl Row for FileRow {
    type Key = asya_for_git_model::RepoPath;

    fn key(&self) -> Self::Key {
        self.0.path.clone()
    }
}

list_model!(qobject::CommitDetails, FileRow, ROLES, cell);

/// The mark of a file and its word.
const fn change(kind: ChangeKind) -> (&'static str, &'static str) {
    match kind {
        ChangeKind::Modified | ChangeKind::TypeChanged => ("modified", "modified"),
        ChangeKind::Added => ("added", "added"),
        ChangeKind::Copied => ("added", "copied"),
        ChangeKind::Deleted => ("deleted", "deleted"),
        ChangeKind::Renamed => ("renamed", "renamed"),
        ChangeKind::Conflicted => ("conflicted", "conflicted"),
    }
}

pub(super) fn cell(row: &FileRow, role: &str) -> QVariant {
    let file = &row.0;
    let count = |lines: Option<u32>| QVariant::from(&lines.map_or(-1, |lines| i32::try_from(lines).unwrap_or(i32::MAX)));
    match role {
        "folder" => text(&file.path.folder()),
        "name" => text(&file.path.file_name()),
        "change" => text(change(file.kind).0),
        "added" => count(file.lines.map(|lines| lines.0)),
        "removed" => count(file.lines.map(|lines| lines.1)),
        "spoken" => text(&spoken(file)),
        _ => QVariant::default(),
    }
}

pub(super) fn spoken(file: &FileChange) -> String {
    let parts = [
        Some(format!("{}, {}", file.path, change(file.kind).1)),
        file.from.as_ref().map(|from| format!(" from {from}")),
        file.lines.map(|(added, removed)| format!(", {added} {} added, {removed} deleted", if added == 1 { "line" } else { "lines" })),
    ];
    parts.into_iter().flatten().collect()
}

/// What has to be compared for it. None for what has no diff.
fn compared(chosen: &Chosen) -> Option<Compared> {
    match chosen {
        Chosen::One(row) => Some(Compared::Commit(row.commit.id.clone())),
        Chosen::Several { newest, oldest, .. } => {
            Some(Compared::Between(Revision::Parent(oldest.clone(), 1), Revision::Object(newest.clone())))
        }
        Chosen::Nothing | Chosen::Apart(_) | Chosen::Unclear { .. } => None,
    }
}

fn is_same(one: &Chosen, other: &Chosen) -> bool {
    match (one, other) {
        (Chosen::One(one), Chosen::One(other)) => one.commit.id == other.commit.id,
        _ => one == other,
    }
}

impl qobject::CommitDetails {
    fn show(mut self: Pin<&mut Self>, chosen: Chosen) {
        let is_known = self.chosen.as_ref().is_some_and(|known| is_same(known, &chosen)) && self.state.to_string() != "failed";
        self.as_mut().rust_mut().take(&chosen);
        let compared = compared(&chosen);
        self.as_mut().rust_mut().chosen = Some(chosen);
        // A commit never changes: only its tags can be others.
        if !is_known {
            {
                let mut this = self.as_mut().rust_mut();
                (this.files, this.added, this.removed, this.current) = (-1, 0, 0, -1);
                this.signature = QString::default();
                this.signature_warns = false;
                this.reading.forget();
                this.checking.forget();
            }
            self.as_mut().show_rows(&[]);
            diff::show(Spot::History, None);
            if let (Some(compared), Some(repo)) = (compared, open::repo()) {
                self.as_mut().read(&repo, compared);
            }
        }
        self.shown_changed();
    }

    fn read(mut self: Pin<&mut Self>, repo: &Repo, compared: Compared) {
        let thread = self.qt_thread();
        if let Compared::Commit(id) = &compared {
            let (repo, id) = (repo.clone(), id.clone());
            self.as_mut().rust_mut().checking.ask(thread.clone(), async move { repo.signature(&id).await }, |mut object, answer| {
                // Without an answer nothing is said of it.
                let (words, warns) = history::signature(answer.unwrap_or(SignatureState::None));
                {
                    let mut this = object.as_mut().rust_mut();
                    this.signature = QString::from(words);
                    this.signature_warns = warns;
                }
                object.shown_changed();
            });
        }
        let asked = repo.clone();
        let question = async move { asked.files(&compared).await };
        self.as_mut().rust_mut().reading.ask(thread, question, |mut object, answer: Result<Vec<FileChange>, Failure>| match answer {
            Ok(files) => {
                let rows: Vec<_> = files.into_iter().map(FileRow).collect();
                let sum = |count: fn((u32, u32)) -> u32| {
                    let all = rows.iter().filter_map(|row| row.0.lines).map(count).fold(0_u32, u32::saturating_add);
                    i32::try_from(all).unwrap_or(i32::MAX)
                };
                let (added, removed) = (sum(|lines| lines.0), sum(|lines| lines.1));
                object.as_mut().show_rows(&rows);
                {
                    let mut this = object.as_mut().rust_mut();
                    this.files = i32::try_from(rows.len()).unwrap_or(i32::MAX);
                    (this.added, this.removed) = (added, removed);
                }
                object.choose(0);
            }
            Err(failure) => {
                {
                    let mut this = object.as_mut().rust_mut();
                    this.state = QString::from("failed");
                    this.text = QString::from(&failure.to_string());
                }
                object.shown_changed();
            }
        });
    }

    fn choose(mut self: Pin<&mut Self>, row: i32) {
        let file = usize::try_from(row).ok().and_then(|row| self.rows.get(row)).map(|row| Wanted::from(&row.0));
        let target = match (file, self.chosen.as_ref().and_then(compared), open::repo()) {
            (Some(file), Some(compared), Some(repo)) => Some(Target { repo, compared, file }),
            _ => None,
        };
        self.as_mut().rust_mut().current = if target.is_some() { row } else { -1 };
        diff::show(Spot::History, target);
        self.shown_changed();
    }

    fn tick(mut self: Pin<&mut Self>) {
        let Some(Chosen::One(row)) = &self.chosen else { return };
        let words = QString::from(&when(row.commit.author.time));
        if self.when != words {
            self.as_mut().rust_mut().when = words;
            self.shown_changed();
        }
    }
}

impl CommitDetailsRust {
    /// The words of what is chosen.
    fn take(&mut self, chosen: &Chosen) {
        let several = |count: usize| QString::from(&format!("{} chosen", doing::commits(count)));
        self.text = QString::default();
        match chosen {
            Chosen::Nothing => self.state = QString::from("nothing"),
            Chosen::Several { count, .. } => (self.state, self.summary) = (QString::from("several"), several(*count)),
            Chosen::Unclear { count, why } => {
                let state = if why.is_some() { "failed" } else { "several" };
                (self.state, self.summary) = (QString::from(state), several(*count));
                self.text = QString::from(why.as_deref().unwrap_or_default());
            }
            Chosen::Apart(count) => {
                (self.state, self.summary) = (QString::from("apart"), several(*count));
                self.text =
                    QString::from("They are not made one on the other, so there is no joint diff. Choose commits that stand together.");
            }
            Chosen::One(row) => {
                let commit = &row.commit;
                self.state = QString::from("one");
                self.summary = QString::from(&history::summary(commit));
                self.body = QString::from(&shown::lines(commit.body.trim()));
                self.person = QString::from(&shown::line(&commit.author.person.name));
                self.email = QString::from(&shown::line(&commit.author.person.email));
                self.picture = QString::from(&pictures::of(&commit.author.person.email));
                let other = (commit.committer.person != commit.author.person).then_some(commit.committer.person.name.as_str());
                self.committer = QString::from(&shown::line(other.unwrap_or_default()));
                let people: Vec<_> = commit.co_authors.iter().map(|person| shown::line(&person.name)).collect();
                self.co_authors = QString::from(&people.join(", "));
                self.when = QString::from(&when(commit.author.time));
                self.time = milliseconds(commit.author.time);
                self.commit_id = QString::from(commit.id.as_str());
                self.short_id = QString::from(ObjectId::short(&commit.id));
                let tags: Vec<_> = commit.tags.iter().map(ToString::to_string).collect();
                self.tags = texts(tags.iter().map(String::as_str));
            }
        }
    }
}

impl cxx_qt::Initialize for qobject::CommitDetails {
    fn initialize(self: Pin<&mut Self>) {
        history::told().listen(self.qt_thread(), |object, told| {
            if let Told::Chosen(chosen) = told {
                object.show(chosen);
            }
        });
        self.show(history::chosen());
    }
}

#[cfg(test)]
mod tests {
    use asya_for_git_model::RepoPath;

    use super::*;

    #[test]
    fn a_file_is_read_out() {
        let mut file = FileChange {
            path: RepoPath::new("sails/mast.rs").unwrap(),
            from: Some(RepoPath::new("mast.rs").unwrap()),
            kind: ChangeKind::Renamed,
            modes: (None, None),
            old: None,
            new: None,
            lines: Some((3, 1)),
        };
        assert_eq!(spoken(&file), "sails/mast.rs, renamed from mast.rs, 3 lines added, 1 deleted");
        file.lines = Some((1, 2));
        assert_eq!(spoken(&file), "sails/mast.rs, renamed from mast.rs, 1 line added, 2 deleted");
        (file.from, file.kind, file.lines) = (None, ChangeKind::Copied, None);
        assert_eq!(spoken(&file), "sails/mast.rs, copied");
    }

    #[test]
    fn several_are_said_before_their_diff_is_known() {
        let mut details = CommitDetailsRust::default();
        details.take(&Chosen::Unclear { count: 3, why: None });
        assert_eq!((details.state.to_string().as_str(), details.summary.to_string().as_str()), ("several", "3 commits chosen"));
        details.take(&Chosen::Unclear { count: 3, why: Some("The folder is gone.".into()) });
        assert_eq!((details.state.to_string().as_str(), details.text.to_string().as_str()), ("failed", "The folder is gone."));
        assert_eq!(compared(&Chosen::Unclear { count: 3, why: None }), None);
    }

    #[test]
    fn neighbours_are_compared_from_before_the_oldest() {
        let id = |digit: &str| ObjectId::parse(&digit.repeat(40)).unwrap();
        let several = Chosen::Several { newest: id("a"), oldest: id("b"), count: 3 };
        assert_eq!(compared(&several), Some(Compared::Between(Revision::Parent(id("b"), 1), Revision::Object(id("a")))));
        assert_eq!((compared(&Chosen::Apart(2)), compared(&Chosen::Nothing)), (None, None));
    }
}
