//! `CommitList`: the commits of what is checked out, or those that it and another branch have alone. Only the rows near the viewport are read: the
//! view says with `see` which ones it shows.

use core::pin::Pin;
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    ops::Range,
    time::Duration,
};

use asya_for_git_core::{Action, Ahead, Command, CommitRow, Event, History, HistoryOf, MergeKind, Part, Place, Repo};
use asya_for_git_model::{Failure, Head, ObjectId, Revision, TagName};
use asya_for_git_store::Dates;
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QHash, QHashPair_i32_QByteArray, QModelIndex, QString, QVariant, QVector};

use super::{
    shell,
    values::{FIRST_ROLE, role_names, text},
};
use crate::{
    asking::Asking,
    desk::{self, News},
    doing,
    history::{
        self, Choice, Chosen, Other, Told,
        rewriting::{self, Change},
    },
    notices, open, pictures, shown, tags,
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
        #[qproperty(i32, count, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, state, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, text, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, cut_off, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, looking, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, absolute, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, comparing, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, other, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, here, READ, NOTIFY = shown_changed)]
        #[qproperty(i32, side, READ, NOTIFY = shown_changed)]
        #[qproperty(i32, behind, READ, NOTIFY = shown_changed)]
        #[qproperty(i32, ahead, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, foresight, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, mergeable, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, warns, READ, NOTIFY = shown_changed)]
        #[qproperty(i32, chosen_count, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, limited, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, rearrangeable, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, why_not_rewrite, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, why_not_reset, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, has_remote, READ, NOTIFY = shown_changed)]
        type CommitList = super::CommitListRust;

        /// Something of it is another than before.
        #[qsignal]
        fn shown_changed(self: Pin<&mut CommitList>);

        /// The list is another one: the view begins with row `top`, and the keyboard is at `current`. That one is brought into sight only if the view
        /// `follows` it.
        #[qsignal]
        fn placed(self: Pin<&mut CommitList>, top: i32, current: i32, follows: bool);

        /// These rows are in sight.
        #[qinvokable]
        fn see(self: Pin<&mut CommitList>, first: i32, last: i32);

        /// Chooses this row alone (0), one more or less (1), or all from the last choice to here (2): `ListPane.Choice`.
        #[qinvokable]
        fn choose(self: Pin<&mut CommitList>, row: i32, how: i32);

        /// Shows only those with these words. Empty for all.
        #[qinvokable]
        fn look_for(self: Pin<&mut CommitList>, words: &QString);

        /// 0 for the commits that only the other branch has, 1 for those that only this one has.
        #[qinvokable]
        fn show_side(self: Pin<&mut CommitList>, side: i32);

        /// Ends comparing.
        #[qinvokable]
        fn end_comparing(self: &CommitList);

        /// Merges the other branch into the one that is checked out.
        #[qinvokable]
        fn merge(self: &CommitList);

        /// What the menu of a row does: "copy-id", "revert", "cherry-pick", "cherry-pick-to", "check-out", "reword", "squash",
        /// "reset", "at-service", "tag", "branch", "undo". It is about all chosen rows
        /// where that makes sense. The row is known by its commit, since the list can be another one by then.
        #[qinvokable]
        fn act(self: &CommitList, what: &QString, commit: &QString);

        /// Puts the chosen commits over the one in this row, or under the last one.
        #[qinvokable]
        fn put_before(self: &CommitList, row: i32);

        /// Puts them one row up (-1) or down (1).
        #[qinvokable]
        fn shift(self: &CommitList, by: i32);

        /// Makes one commit of them and the one in this row. A dialog asks for its message.
        #[qinvokable]
        fn squash_onto(self: &CommitList, row: i32);

        /// The chosen commits, one a line, the oldest first, for the dialog that cherry-picks: the id, and after it the summary.
        #[qinvokable]
        fn chosen_commits(self: &CommitList) -> QString;

        /// Deletes a tag, after the question whether at the remote too.
        #[qinvokable]
        fn delete_tag(self: &CommitList, name: &QString);

        /// Sends a tag to the remote.
        #[qinvokable]
        fn push_tag(self: &CommitList, name: &QString);

        /// A minute went by: "4 minutes ago" is another time now.
        #[qinvokable]
        fn tick(self: Pin<&mut CommitList>);
    }

    unsafe extern "RustQt" {
        #[inherit]
        #[cxx_name = "beginInsertRows"]
        unsafe fn begin_insert_rows(self: Pin<&mut CommitList>, parent: &QModelIndex, first: i32, last: i32);

        #[inherit]
        #[cxx_name = "endInsertRows"]
        fn end_insert_rows(self: Pin<&mut CommitList>);

        #[inherit]
        #[cxx_name = "beginResetModel"]
        unsafe fn begin_reset_model(self: Pin<&mut CommitList>);

        #[inherit]
        #[cxx_name = "endResetModel"]
        fn end_reset_model(self: Pin<&mut CommitList>);

        #[inherit]
        fn index(self: &CommitList, row: i32, column: i32, parent: &QModelIndex) -> QModelIndex;

        #[inherit]
        #[qsignal]
        #[cxx_name = "dataChanged"]
        fn data_changed(self: Pin<&mut CommitList>, first: &QModelIndex, last: &QModelIndex, roles: &QVector_i32);
    }

    extern "RustQt" {
        #[qinvokable]
        #[cxx_override]
        fn data(self: &CommitList, index: &QModelIndex, role: i32) -> QVariant;

        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "roleNames"]
        fn role_names(self: &CommitList) -> QHash_i32_QByteArray;

        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "rowCount"]
        fn row_count(self: &CommitList, parent: &QModelIndex) -> i32;
    }

    impl cxx_qt::Threading for CommitList {}
    impl cxx_qt::Initialize for CommitList {}
}

const ROLES: [&str; 12] =
    ["ready", "commitId", "summary", "person", "picture", "when", "made", "tags", "notPushed", "picked", "merge", "spoken"];
/// So many rows are read at once.
const PIECE: usize = 100;
/// So many pieces are kept.
const KEPT: usize = 60;
/// And so many next to what is in sight when that is too much.
const NEAR: usize = 10;
/// So many commits are looked through at once, and so many are shown of those that fit.
const LOOKED: usize = 500;
/// Git is not asked about chosen commits before the choice rests this long.
const REST: Duration = Duration::from_millis(200);
const FOUND: usize = 2000;

/// Behind [`qobject::CommitList`].
#[derive(Default)]
#[allow(clippy::struct_excessive_bools, reason = "each is a property of the object")]
pub struct CommitListRust {
    count: i32,
    /// "loading", "ready", "empty" or "failed".
    state: QString,
    text: QString,
    cut_off: bool,
    /// It still looks for more that fit.
    looking: bool,
    absolute: bool,
    comparing: bool,
    other: QString,
    here: QString,
    side: i32,
    behind: i32,
    ahead: i32,
    foresight: QString,
    mergeable: bool,
    warns: bool,
    chosen_count: i32,
    /// There is more that fits than is shown.
    limited: bool,
    /// The rows are the history of what is checked out, one after the other: they can be put into another order.
    rearrangeable: bool,
    /// Why commits can't be changed, and why the branch can't be reset. Empty if they can.
    why_not_rewrite: QString,
    why_not_reset: QString,
    /// Without one no commit can have been pushed.
    has_remote: bool,
    /// Whose history it is.
    spot: Option<open::Spot>,
    history: History,
    pieces: HashMap<usize, Vec<CommitRow>>,
    /// What is looked for, and what was found: the place in the history, and the commit.
    words: String,
    found: Vec<(usize, CommitRow)>,
    seen: Range<usize>,
    choice: Choice,
    compared: Option<Other>,
    foreseen: Option<Ahead>,
    reading: Asking,
    filling: Asking,
    /// The rows that `filling` asked for.
    asked: Option<Range<usize>>,
    finding: Asking,
    foreseeing: Asking,
    picturing: Asking,
    /// Who has no picture at the service.
    faceless: HashSet<String>,
    /// Looks whether the chosen commits follow one another.
    judging: Asking,
    /// The service can't be asked at the moment.
    is_faceless: bool,
}

fn signed(number: usize) -> i32 {
    i32::try_from(number).unwrap_or(i32::MAX)
}

fn index(number: i32) -> usize {
    usize::try_from(number).unwrap_or(0)
}

/// Milliseconds since 1970, as JavaScript has them.
#[allow(clippy::cast_precision_loss, reason = "a date far outside of what anybody writes")]
pub(super) fn milliseconds(time: std::time::SystemTime) -> f64 {
    match time.duration_since(std::time::UNIX_EPOCH) {
        Ok(after) => after.as_millis() as f64,
        Err(before) => -(before.duration().as_millis() as f64),
    }
}

/// "4 minutes ago".
pub(super) fn when(time: std::time::SystemTime) -> String {
    doing::ago(std::time::SystemTime::now().duration_since(time).unwrap_or_default())
}

impl CommitListRust {
    fn rows(&self) -> usize {
        if self.words.is_empty() { self.history.count() } else { self.found.len() }
    }

    fn row(&self, row: usize) -> Option<&CommitRow> {
        if self.words.is_empty() {
            self.pieces.get(&(row / PIECE))?.get(row % PIECE)
        } else {
            self.found.get(row).map(|(_, commit)| commit)
        }
    }

    /// The place of a row in the history.
    fn place(&self, row: usize) -> Option<usize> {
        if self.words.is_empty() { Some(row) } else { self.found.get(row).map(|(place, _)| *place) }
    }

    fn id(&self, row: usize) -> Option<&ObjectId> {
        self.history.id(self.place(row)?)
    }

    /// A commit for the dialog that cherry-picks. One that was not read yet has no summary there.
    fn line_of(&self, id: &ObjectId, row: usize) -> String {
        match self.row(row) {
            Some(read) if read.commit.id == *id => format!("{} {}", id.as_str(), history::summary(&read.commit)),
            _ => id.as_str().to_owned(),
        }
    }

    fn chosen_ids(&self) -> Vec<ObjectId> {
        self.choice.rows().iter().filter_map(|row| self.id(*row).cloned()).collect()
    }

    /// Nothing of the history before stays, nor an answer for it.
    fn drop_rows(&mut self) {
        self.pieces.clear();
        self.found.clear();
        self.looking = false;
        self.limited = false;
        self.asked = None;
        self.filling.forget();
        self.finding.forget();
    }

    fn keep(&mut self, from: usize, rows: Vec<CommitRow>) {
        if self.pieces.len() > KEPT {
            let at = self.seen.start / PIECE;
            self.pieces.retain(|piece, _| piece.abs_diff(at) <= NEAR);
        }
        let mut rows = rows.into_iter();
        for piece in from / PIECE.. {
            let of_piece: Vec<_> = rows.by_ref().take(PIECE).collect();
            if of_piece.is_empty() {
                break;
            }
            self.pieces.insert(piece, of_piece);
        }
    }

    /// The whole pieces that are missing around what is in sight.
    fn missing(&self) -> Option<Range<usize>> {
        let count = self.history.count();
        if !self.words.is_empty() || count == 0 {
            return None;
        }
        let last = (self.seen.end.saturating_add(PIECE / 2).min(count - 1)) / PIECE;
        let mut missing =
            (self.seen.start.saturating_sub(PIECE / 2).min(count - 1) / PIECE..=last).filter(|piece| !self.pieces.contains_key(piece));
        let first = missing.next()?;
        Some(first * PIECE..(missing.next_back().unwrap_or(first) + 1) * PIECE)
    }

    fn cell(&self, row: usize, role: &str) -> QVariant {
        let Some(read @ CommitRow { commit, is_not_pushed }) = self.row(row) else {
            return match role {
                "ready" | "notPushed" | "merge" => QVariant::from(&false),
                "picked" => QVariant::from(&self.choice.has(row)),
                "made" => QVariant::from(&0.0_f64),
                "spoken" => text("Reading this commit"),
                _ => text(""),
            };
        };
        match role {
            "ready" => QVariant::from(&true),
            "commitId" => text(commit.id.as_str()),
            "summary" => text(&history::summary(commit)),
            "person" => text(&shown::line(&commit.author.person.name)),
            "picture" => text(&pictures::of(&commit.author.person.email)),
            "when" => text(&when(commit.author.time)),
            "made" => QVariant::from(&milliseconds(commit.author.time)),
            // One a line: the name of a tag has no line break in it.
            "tags" => text(&commit.tags.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n")),
            "notPushed" => QVariant::from(is_not_pushed),
            "picked" => QVariant::from(&self.choice.has(row)),
            "merge" => QVariant::from(&commit.is_merge()),
            "spoken" => text(&history::spoken(read, &when(commit.author.time))),
            _ => QVariant::default(),
        }
    }
}

/// Whether what lies between the ends of these neighbours is what they did. Mostly the ids say it, of however many there are; only where a merge brought
/// others in, the commits themselves are read, and not more than for one look.
async fn have_joint_diff(repo: &Repo, history: &History, first: usize, count: usize) -> Result<bool, Failure> {
    let last = first + count - 1;
    let (Some(newest), Some(oldest)) = (history.id(first), history.id(last)) else { return Ok(false) };
    let range = |from: &ObjectId, to: &ObjectId| HistoryOf::Of(Revision::Range(Box::new(from.clone().into()), Box::new(to.clone().into())));
    // If the oldest has anything that the newest has not, it is of another line.
    if repo.history(&range(newest, oldest)).await?.count() > 0 {
        return Ok(false);
    }
    let after = repo.history(&range(oldest, newest)).await?;
    let above = (first..last).filter_map(|place| history.id(place)).collect();
    let ids: Vec<_> = (0..after.count()).filter_map(|place| after.id(place)).collect();
    if history::are_all(&above, ids.into_iter()) {
        return Ok(true);
    }
    if count > LOOKED {
        return Ok(false);
    }
    let commits: Vec<_> = repo.commits(history, first, count).await?.into_iter().map(|row| row.commit).collect();
    Ok(commits.len() == count && history::is_one_line(&commits))
}

impl qobject::CommitList {
    fn data(&self, index: &QModelIndex, role: i32) -> QVariant {
        let role = usize::try_from(role - FIRST_ROLE).ok().and_then(|role| ROLES.get(role));
        match (usize::try_from(index.row()), role) {
            (Ok(row), Some(role)) => self.rust().cell(row, role),
            _ => QVariant::default(),
        }
    }

    fn role_names(&self) -> QHash<QHashPair_i32_QByteArray> {
        role_names(&ROLES)
    }

    fn row_count(&self, parent: &QModelIndex) -> i32 {
        if parent.is_valid() { 0 } else { self.count }
    }

    fn touched(self: Pin<&mut Self>, rows: Range<usize>, roles: &[&str]) {
        let end = rows.end.min(index(self.count));
        if rows.start >= end {
            return;
        }
        let root = QModelIndex::default();
        let (first, last) = (self.index(signed(rows.start), 0, &root), self.index(signed(end - 1), 0, &root));
        let mut numbers = QVector::<i32>::default();
        for (number, _) in (FIRST_ROLE..).zip(ROLES).filter(|(_, role)| roles.contains(role)) {
            numbers.append(number);
        }
        self.data_changed(&first, &last, &numbers);
    }

    fn replace(mut self: Pin<&mut Self>, change: impl FnOnce(&mut CommitListRust)) {
        // SAFETY: the rows are others only between the two calls.
        unsafe { self.as_mut().begin_reset_model() };
        {
            let mut this = self.as_mut().rust_mut();
            change(&mut this);
            let count = signed(this.rows());
            this.count = count;
        }
        self.end_reset_model();
    }

    // --- Reading -------------------------------------------------------------------------------------------------------------------------------

    /// Another repository or worktree: nothing of the one before stays.
    fn begin_again(mut self: Pin<&mut Self>) {
        rewriting::forget();
        self.as_mut().replace(|this| {
            this.spot = open::here();
            (this.history, this.seen, this.choice) = (History::default(), 0..0, Choice::default());
            this.drop_rows();
            this.words.clear();
            (this.compared, this.foreseen) = (None, None);
            this.faceless.clear();
            this.is_faceless = false;
            this.picturing.forget();
            this.foreseeing.forget();
            this.judging.forget();
            this.side = 0;
            this.state = QString::from("loading");
            this.text = QString::default();
        });
        history::choose(Chosen::Nothing);
        self.read();
    }

    fn of(&self) -> HistoryOf {
        match (&self.compared, self.side) {
            (None, _) => HistoryOf::Here,
            (Some(other), 0) => HistoryOf::Behind(Revision::Ref(other.reference.clone())),
            (Some(other), _) => HistoryOf::Ahead(Revision::Ref(other.reference.clone())),
        }
    }

    fn read(mut self: Pin<&mut Self>) {
        let Some(repo) = open::repo() else {
            self.as_mut().rust_mut().reading.forget();
            self.tell();
            return;
        };
        let (thread, of) = (self.qt_thread(), self.of());
        // What is in sight comes with the list, so that nothing is empty for a moment.
        let from = self.seen.start / PIECE * PIECE;
        let question = async move {
            let history = repo.history(&of).await?;
            let from = if from < history.count() { from } else { 0 };
            let rows = repo.commits(&history, from, 2 * PIECE).await?;
            Ok::<_, Failure>((history, from, rows))
        };
        self.as_mut().rust_mut().reading.ask(thread, question, Self::arrived);
        self.as_mut().foresee();
        self.tell();
    }

    fn arrived(mut self: Pin<&mut Self>, answer: Result<(History, usize, Vec<CommitRow>), Failure>) {
        let (history, from, rows) = match answer {
            Ok(answer) => answer,
            Err(failure) => {
                self.as_mut().replace(|this| {
                    this.history = History::default();
                    this.drop_rows();
                    this.state = QString::from("failed");
                    this.text = QString::from(&failure.to_string());
                });
                self.tell();
                return;
            }
        };
        if history == self.history && self.state.to_string() != "loading" {
            // Tags may be others.
            let all = 0..usize::MAX;
            {
                let mut this = self.as_mut().rust_mut();
                this.pieces.clear();
                this.asked = None;
                this.keep(from, rows);
            }
            self.as_mut().touched(all, &ROLES);
            self.as_mut().fill();
            self.tell();
            return;
        }
        let (chosen, top) = (self.chosen_ids(), self.id(self.seen.start).cloned());
        let is_whole = self.words.is_empty();
        // A list that is searched has other rows, but takes them all the same: they are not for a later history. What is compared is another history.
        let followed = if self.compared.is_none() { rewriting::followed(&history) } else { None };
        let followed = followed.filter(|_| is_whole);
        let follows = followed.is_some();
        let chosen: HashSet<_> = chosen.into_iter().collect();
        // Once through the list for all of them together.
        let has = |row: &usize| history.id(*row).is_some_and(|id| chosen.contains(id));
        let again: Vec<_> = match followed {
            Some(rows) => rows,
            None if is_whole && !chosen.is_empty() => (0..history.count()).filter(has).take(chosen.len()).collect(),
            None => Vec::new(),
        };
        // Who looks at the newest commits wants to see those that come.
        let top = top.filter(|_| self.seen.start > 0).and_then(|id| history.row_of(&id)).unwrap_or(0);
        let current = again.first().copied().or_else(|| (is_whole && history.count() > 0).then_some(0));
        let choice = if again.is_empty() { Choice::of(current) } else { Choice::of(again) };
        self.as_mut().replace(|this| {
            this.state = QString::from(if history.count() == 0 { "empty" } else { "ready" });
            this.text = QString::default();
            this.drop_rows();
            this.history = history;
            this.choice = choice;
            this.keep(from, rows);
        });
        if is_whole {
            self.as_mut().placed(signed(top), current.map_or(-1, signed), follows);
            self.as_mut().say_chosen();
        } else {
            self.as_mut().look_on(0);
        }
        self.as_mut().fill();
        self.tell();
    }

    fn see(mut self: Pin<&mut Self>, first: i32, last: i32) {
        self.as_mut().rust_mut().seen = index(first)..index(last);
        self.as_mut().fill();
        self.look_for_faces();
    }

    /// Reads what is missing around the rows in sight. A question for rows that are not in sight any more is dropped; one for the same rows goes on,
    /// or nothing would arrive while the list is pulled.
    fn fill(mut self: Pin<&mut Self>) {
        let (Some(range), Some(repo)) = (self.missing(), open::repo()) else { return };
        if self.asked.as_ref() == Some(&range) {
            return;
        }
        self.as_mut().rust_mut().asked = Some(range.clone());
        let (thread, history, from) = (self.qt_thread(), self.history.clone(), range.start);
        let question = async move { repo.commits(&history, range.start, range.len()).await };
        self.as_mut().rust_mut().filling.ask(thread, question, move |mut object, answer| {
            object.as_mut().rust_mut().asked = None;
            match answer {
                Ok(rows) => {
                    let filled = from..from + rows.len();
                    object.as_mut().rust_mut().keep(from, rows);
                    object.as_mut().touched(filled.clone(), &ROLES);
                    object.as_mut().look_for_faces();
                    // The one that is chosen may have been among them.
                    if object.choice.rows().len() == 1 && object.choice.rows().iter().all(|row| filled.contains(row)) {
                        object.say_chosen();
                    }
                }
                Err(failure) => tracing::warn!(?failure.kind, "commits could not be read"),
            }
        });
    }

    /// Asks the service for the pictures of those in sight who have none yet. The core keeps what it was told.
    fn look_for_faces(mut self: Pin<&mut Self>) {
        let mut asked = HashSet::new();
        let without = |commit: &&CommitRow| {
            let email = &commit.commit.author.person.email;
            !self.faceless.contains(email) && pictures::of(email).is_empty() && asked.insert(email.clone())
        };
        let rows = self.seen.start..self.seen.end.min(self.seen.start + PIECE);
        let commits: Vec<_> = rows.filter_map(|row| self.row(row)).filter(without).map(|row| row.commit.clone()).collect();
        let Some(repo) = open::repo().filter(|_| !commits.is_empty() && !self.is_faceless) else { return };
        let thread = self.qt_thread();
        let question = async move {
            let (mut faceless, mut is_out) = (Vec::new(), false);
            for commit in commits {
                match repo.author_picture(&commit).await {
                    Ok(Some(picture)) => drop(pictures::give(&commit.author.person.email, &picture.bytes)),
                    Ok(None) => faceless.push(commit.author.person.email),
                    Err(_) => {
                        is_out = true;
                        break;
                    }
                }
            }
            (faceless, is_out)
        };
        self.as_mut().rust_mut().picturing.ask(thread, question, |mut object, (faceless, is_out)| {
            {
                let mut this = object.as_mut().rust_mut();
                this.faceless.extend(faceless);
                this.is_faceless = is_out;
            }
            object.as_mut().touched(0..usize::MAX, &["picture"]);
            if object.choice.rows().len() == 1 {
                object.say_chosen();
            }
        });
    }

    /// Puts what follows from the rest where QML sees it.
    fn tell(mut self: Pin<&mut Self>) {
        {
            let here = open::repo().and_then(|repo| repo.status()).map(|status| match &status.head {
                Head::Branch(name, _) | Head::Unborn(name) => name.to_string(),
                Head::Detached(id) => id.short().to_owned(),
            });
            let here = here.unwrap_or_default();
            let mut this = self.as_mut().rust_mut();
            let this = &mut *this;
            this.cut_off = this.history.is_cut_off();
            this.absolute = desk::settings().appearance.dates == Dates::Absolute;
            this.comparing = this.compared.is_some();
            let possible = open::repo().as_ref().map(Repo::possible);
            let why_not = |action| QString::from(possible.as_ref().and_then(|possible| possible.why_not(action)).unwrap_or_default());
            (this.why_not_rewrite, this.why_not_reset) = (why_not(Action::RewriteCommits), why_not(Action::ResetToCommit));
            this.has_remote = open::repo().is_some_and(|repo| !repo.remotes().is_empty());
            this.rearrangeable = !this.comparing && this.words.is_empty() && this.why_not_rewrite.is_empty();
            this.other = QString::from(this.compared.as_ref().map_or("", |other| other.name.as_str()));
            this.here = QString::from(&here);
            this.chosen_count = signed(this.choice.rows().len());
            let foreseen = this.foreseen.as_ref().zip(this.compared.as_ref());
            let seen = foreseen.map(|(ahead, other)| history::foresight(ahead, &other.name, &here));
            let count = |number: u32| i32::try_from(number).unwrap_or(i32::MAX);
            (this.behind, this.ahead) = foreseen.map_or((0, 0), |(ahead, _)| (count(ahead.behind), count(ahead.ahead)));
            this.foresight = QString::from(seen.as_ref().map_or("", |seen| seen.text.as_str()));
            this.mergeable = seen.as_ref().is_some_and(|seen| seen.is_possible);
            this.warns = seen.is_some_and(|seen| seen.warns);
        }
        self.shown_changed();
    }

    // --- Choosing ------------------------------------------------------------------------------------------------------------------------------

    fn choose(mut self: Pin<&mut Self>, row: i32, how: i32) {
        let row = index(row);
        if row >= index(self.count) {
            return;
        }
        {
            let mut this = self.as_mut().rust_mut();
            match how {
                1 => this.choice.toggle(row),
                2 => this.choice.range(row),
                _ => this.choice.only(row),
            }
        }
        self.as_mut().touched(0..usize::MAX, &["picked"]);
        self.as_mut().say_chosen();
        self.tell();
    }

    fn say_chosen(mut self: Pin<&mut Self>) {
        self.as_mut().rust_mut().judging.forget();
        let rows = self.choice.rows();
        let places: Vec<_> = rows.iter().filter_map(|row| self.place(*row)).collect();
        match places.as_slice() {
            [] => history::choose(Chosen::Nothing),
            // What is not read yet is told when it is.
            [_] => {
                if let Some(row) = rows.first().and_then(|row| self.row(*row)) {
                    history::choose(Chosen::One(Box::new(row.clone())));
                }
            }
            [first, ..] if history::follow_each_other(&places) => {
                let (first, count) = (*first, places.len());
                self.judge(first, count);
            }
            _ => history::choose(Chosen::Apart(places.len())),
        }
    }

    /// Neighbours in the list can be of lines of history beside each other, which have no joint diff. Git is asked once the choice rests: with Shift held
    /// down it is another one at every moment.
    fn judge(mut self: Pin<&mut Self>, first: usize, count: usize) {
        let (Some(newest), Some(oldest)) = (self.history.id(first).cloned(), self.history.id(first + count - 1).cloned()) else { return };
        let several = Chosen::Several { newest, oldest, count };
        // A commit never changes, so what is known of them stays so when the list is read again.
        if history::chosen() == several {
            return;
        }
        history::choose(Chosen::Unclear { count, why: None });
        let Some(repo) = open::repo() else { return };
        let (thread, history) = (self.qt_thread(), self.history.clone());
        let question = async move {
            tokio::time::sleep(REST).await;
            Ok::<_, Failure>(if have_joint_diff(&repo, &history, first, count).await? { several } else { Chosen::Apart(count) })
        };
        self.as_mut().rust_mut().judging.ask(thread, question, move |_, answer| {
            history::choose(answer.unwrap_or_else(|failure| Chosen::Unclear { count, why: Some(failure.to_string()) }));
        });
    }

    // --- Looking for commits -------------------------------------------------------------------------------------------------------------------

    fn look_for(mut self: Pin<&mut Self>, words: &QString) {
        let words = words.to_string().trim().to_owned();
        if words == self.words {
            return;
        }
        let chosen = self.chosen_ids();
        let row = if words.is_empty() { chosen.first().and_then(|id| self.history.row_of(id)) } else { None };
        self.as_mut().replace(|this| {
            this.words = words;
            this.found.clear();
            this.finding.forget();
            this.looking = false;
            this.limited = false;
            this.choice = Choice::of(row);
        });
        if self.words.is_empty() {
            self.as_mut().placed(row.map_or(0, signed), row.map_or(-1, signed), true);
            self.as_mut().fill();
        } else {
            self.as_mut().look_on(0);
        }
        self.tell();
    }

    /// Looks through the history from here on, piece by piece. What fits is shown at once.
    fn look_on(mut self: Pin<&mut Self>, from: usize) {
        let is_full = self.found.len() >= FOUND;
        let is_over = from >= self.history.count() || is_full;
        {
            let mut this = self.as_mut().rust_mut();
            this.looking = !is_over;
            this.limited = is_full && from < this.history.count();
        }
        let Some(repo) = open::repo().filter(|_| !is_over) else { return };
        let (thread, history, words) = (self.qt_thread(), self.history.clone(), self.words.clone());
        let question = async move {
            let rows = repo.commits(&history, from, LOOKED).await?;
            let count = rows.len();
            let fit = (from..).zip(rows).filter(|(_, row)| history::fits(&row.commit, &words)).collect::<Vec<_>>();
            Ok::<_, Failure>((fit, count))
        };
        self.as_mut().rust_mut().finding.ask(
            thread,
            question,
            move |mut object, answer: Result<(Vec<(usize, CommitRow)>, usize), Failure>| {
                match answer {
                    Ok((fit, count)) => {
                        let at = object.found.len();
                        if !fit.is_empty() {
                            let root = QModelIndex::default();
                            // SAFETY: exactly these come between the two calls.
                            unsafe { object.as_mut().begin_insert_rows(&root, signed(at), signed(at + fit.len() - 1)) };
                            {
                                let mut this = object.as_mut().rust_mut();
                                this.found.extend(fit);
                                let count = signed(this.found.len());
                                this.count = count;
                            }
                            object.as_mut().end_insert_rows();
                        }
                        object.as_mut().look_on(if count == 0 { usize::MAX } else { from + count });
                    }
                    Err(failure) => {
                        let mut this = object.as_mut().rust_mut();
                        this.looking = false;
                        this.text = QString::from(&failure.to_string());
                    }
                }
                object.tell();
            },
        );
    }

    // --- Comparing -----------------------------------------------------------------------------------------------------------------------------

    fn compare(mut self: Pin<&mut Self>, other: Option<Other>) {
        if other == self.compared {
            return;
        }
        {
            let mut this = self.as_mut().rust_mut();
            (this.compared, this.foreseen, this.side) = (other, None, 0);
            this.words.clear();
            this.foreseeing.forget();
        }
        self.show_another_list();
    }

    fn show_side(mut self: Pin<&mut Self>, side: i32) {
        self.as_mut().rust_mut().side = side.clamp(0, 1);
        self.show_another_list();
    }

    fn show_another_list(mut self: Pin<&mut Self>) {
        self.as_mut().replace(|this| {
            (this.history, this.seen, this.choice) = (History::default(), 0..0, Choice::default());
            this.drop_rows();
            this.judging.forget();
            this.state = QString::from("loading");
        });
        history::choose(Chosen::Nothing);
        self.read();
    }

    fn foresee(mut self: Pin<&mut Self>) {
        let (Some(other), Some(repo)) = (self.compared.clone(), open::repo()) else { return };
        let thread = self.qt_thread();
        let question = async move { repo.look_ahead(&Revision::Ref(other.reference)).await };
        self.as_mut().rust_mut().foreseeing.ask(thread, question, |mut object, answer| {
            match answer {
                Ok(ahead) => object.as_mut().rust_mut().foreseen = Some(ahead),
                Err(failure) => {
                    object.as_mut().rust_mut().foreseen = None;
                    tracing::warn!(?failure.kind, "the merge could not be foreseen");
                }
            }
            object.tell();
        });
    }

    fn end_comparing(&self) {
        history::told().tell(&Told::Compare(None));
    }

    fn merge(&self) {
        let (Some(other), Some(repo)) = (self.compared.clone(), open::repo()) else { return };
        // At the commit that the list shows, so that nothing comes in that nobody saw.
        let seen = if self.side == 0 { self.history.id(0).cloned() } else { None };
        desk::spawn(async move {
            let seen = match seen {
                Some(seen) => Some(seen),
                None => match repo.history(&HistoryOf::Behind(Revision::Ref(other.reference.clone()))).await {
                    Ok(history) => history.id(0).cloned(),
                    Err(failure) => return notices::failed("The branch was not merged.", &failure, &[]),
                },
            };
            if let Some(seen) = seen {
                doing::run_in(repo, Command::Merge { other: other.reference, seen, kind: MergeKind::Merge });
            }
        });
    }

    // --- The menu ------------------------------------------------------------------------------------------------------------------------------

    fn act(&self, what: &QString, commit: &QString) {
        let (Ok(id), Some(repo)) = (ObjectId::parse(&commit.to_string()), open::repo()) else { return };
        let chosen = self.chosen_ids();
        let all = if chosen.contains(&id) { chosen } else { vec![id.clone()] };
        match what.to_string().as_str() {
            "copy-id" => shell::qobject::copy_text(&QString::from(&all.iter().map(ObjectId::as_str).collect::<Vec<_>>().join("\n"))),
            // The newest first, as the list has them.
            "revert" => doing::run_in(repo, Command::Revert(all)),
            // The oldest first, as they were made.
            "cherry-pick" => doing::run_in(repo, Command::CherryPick(all.into_iter().rev().collect(), None)),
            "cherry-pick-to" => open::want("cherry-pick", self.lines_of(&all)),
            "check-out" => rewriting::check_out(repo, id),
            "reword" => self.rewrite(self.places_of(&[id]), Change::Reword),
            "squash" => {
                let places = self.places_of(&all);
                if let Some(oldest) = places.last().copied() {
                    self.rewrite(places, Change::Onto(oldest));
                }
            }
            "reset" => {
                if let Some(seen) = self.history.id(0).filter(|_| self.compared.is_none()) {
                    rewriting::reset(repo, id, seen.clone());
                }
            }
            "tag" => open::want("create-tag", id.as_str()),
            "branch" => open::want("new-branch", id.as_str()),
            "undo" => rewriting::undo(repo, id),
            "at-service" => {
                desk::spawn(async move {
                    const TITLE: &str = "The page of the commit could not be opened.";
                    let answer = repo.page(Place::Commit(&id)).await;
                    match (answer, open::core()) {
                        (Ok(Some(page)), Some(core)) => {
                            if let Err(failure) = core.open_page(&page, None).await {
                                notices::failed(TITLE, &failure, &[]);
                            }
                        }
                        (Ok(_), _) => notices::trouble(TITLE, "The service has no page for a commit."),
                        (Err(failure), _) => notices::failed(TITLE, &failure, &[]),
                    }
                });
            }
            other => tracing::error!(other, "a menu asks for what nobody does"),
        }
    }

    // --- Changing commits ----------------------------------------------------------------------------------------------------------------------

    /// These commits for the dialog that cherry-picks, the oldest first.
    fn lines_of(&self, newest_first: &[ObjectId]) -> String {
        // All chosen ones, or the one whose menu is open: that one is in sight.
        let rows: HashMap<_, _> =
            self.choice.rows().iter().copied().chain(self.seen.clone()).filter_map(|row| Some((self.id(row)?, row))).collect();
        let line = |id: &ObjectId| self.line_of(id, rows.get(id).copied().unwrap_or(usize::MAX));
        newest_first.iter().rev().map(line).collect::<Vec<_>>().join("\n")
    }

    fn places_of(&self, commits: &[ObjectId]) -> BTreeSet<usize> {
        commits.iter().filter_map(|id| self.history.row_of(id)).collect()
    }

    fn rewrite(&self, places: BTreeSet<usize>, change: Change) {
        // Only what is checked out can be made again.
        let Some(repo) = open::repo().filter(|_| self.compared.is_none()) else { return };
        if let Some(why) = repo.possible().why_not(Action::RewriteCommits) {
            notices::trouble("The commits were not changed.", &format!("{why}."));
            return;
        }
        // Right after a change the list is still that of before, and the places in it are wrong.
        let is_now = repo.status().is_some_and(|status| status.head.commit() == self.history.id(0));
        if is_now {
            rewriting::begin(repo, self.history.clone(), places, change);
        }
    }

    fn put_before(&self, row: i32) {
        if self.rearrangeable {
            self.rewrite(self.choice.rows().clone(), Change::Before(index(row)));
        }
    }

    fn shift(&self, by: i32) {
        let rows = self.choice.rows();
        let (Some(first), Some(last)) = (rows.first().copied(), rows.last().copied()) else { return };
        let gap = if by < 0 { first.checked_sub(1) } else { Some(last + 2).filter(|gap| *gap <= self.history.count()) };
        if let Some(gap) = gap {
            self.put_before(signed(gap));
        }
    }

    fn squash_onto(&self, row: i32) {
        let row = index(row);
        if self.rearrangeable && !self.choice.has(row) {
            self.rewrite(self.choice.rows().clone(), Change::Onto(row));
        }
    }

    fn chosen_commits(&self) -> QString {
        QString::from(&self.lines_of(&self.chosen_ids()))
    }

    fn delete_tag(&self, name: &QString) {
        if let (Ok(name), Some(repo)) = (TagName::new(name.to_string()), open::repo()) {
            rewriting::delete_tag(repo, name);
        }
    }

    fn push_tag(&self, name: &QString) {
        if let (Ok(name), Some(repo)) = (TagName::new(name.to_string()), open::repo()) {
            tags::push_one(repo, name);
        }
    }

    fn tick(self: Pin<&mut Self>) {
        self.touched(0..usize::MAX, &["when", "spoken"]);
    }
}

impl cxx_qt::Initialize for qobject::CommitList {
    fn initialize(self: Pin<&mut Self>) {
        desk::news().listen(self.qt_thread(), |object, news| match news {
            // It is told for a question about a repository as well.
            News::Repository if object.spot != open::here() => object.begin_again(),
            News::Look => object.tell(),
            _ => {}
        });
        open::events().listen(self.qt_thread(), |mut object, event| match event {
            // Somebody signed in.
            Event::Accounts => {
                object.as_mut().rust_mut().is_faceless = false;
                object.look_for_faces();
            }
            Event::Changed(id, Part::Refs) if open::is_open(id) => {
                object.as_mut().rust_mut().is_faceless = false;
                object.read();
            }
            // The name of what is checked out, and whether there is a remote.
            Event::Changed(id, Part::Status | Part::Settings) if open::is_open(id) => object.tell(),
            _ => {}
        });
        history::told().listen(self.qt_thread(), |object, told| {
            if let Told::Compare(other) = told {
                object.compare(other);
            }
        });
        self.begin_again();
    }
}

#[cfg(test)]
mod tests {
    use std::time::UNIX_EPOCH;

    use asya_for_git_model::{Commit, Person, Signature};

    use super::*;

    #[test]
    fn times_are_those_of_javascript() {
        let second = std::time::Duration::from_secs(1);
        assert_eq!(milliseconds(std::time::UNIX_EPOCH + second).to_bits(), 1000.0_f64.to_bits());
        assert_eq!(milliseconds(std::time::UNIX_EPOCH - second).to_bits(), (-1000.0_f64).to_bits());
    }

    #[test]
    fn a_commit_goes_to_the_dialog_with_its_summary() {
        let id = ObjectId::parse(&"7c".repeat(20)).unwrap();
        let author = Signature { person: Person { name: "Mara".into(), email: "mara@boats.example".into() }, time: UNIX_EPOCH, offset: 0 };
        let commit = Commit {
            id: id.clone(),
            parents: Vec::new(),
            summary: "A longer bow\u{202e}".into(),
            body: String::new(),
            committer: author.clone(),
            author,
            co_authors: Vec::new(),
            tags: Vec::new(),
        };
        let row = CommitRow { commit, is_not_pushed: false };
        let list = CommitListRust { pieces: HashMap::from([(0, vec![row])]), ..CommitListRust::default() };
        assert_eq!(list.line_of(&id, 0), format!("{} A longer bow\\u{{202e}}", id.as_str()));
        assert_eq!(list.line_of(&id, usize::MAX), id.as_str(), "not read yet");
    }

    #[test]
    fn nothing_is_missing_in_an_empty_history() {
        let mut list = CommitListRust { seen: 0..50, ..CommitListRust::default() };
        assert_eq!((list.missing(), list.rows(), list.chosen_ids().len()), (None, 0, 0));
        list.words = "bow".to_owned();
        assert_eq!((list.missing(), list.place(0)), (None, None));
    }
}
