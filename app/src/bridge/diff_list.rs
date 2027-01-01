//! `DiffList`: the diff of one file, as rows for a list and as words around them. Each `DiffView.qml` has one of its own, which shows the file that
//! [`crate::diff::show`] names for its place. What is decided is in `diff/`.

use core::pin::Pin;
use std::sync::Arc;

use asya_for_git_core::{Command, Compared, DiffLook, DiffView, DiffWish, Event, Expand, Matches, Part, Pictures, View};
use asya_for_git_model::{ChangeKind, DiffContent, Failure, LineKind};
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QHash, QHashPair_i32_QByteArray, QList, QModelIndex, QString, QStringList, QVariant, QVector};

use super::values::{FIRST_ROLE, role_names, text, texts};
use crate::{
    asking::Asking,
    changing,
    desk::{self, News},
    diff::{self, About, Change, Choice, MORE, RowShown, Sheet, Spot, State, Target, pictures::Held},
    doing, notices, open,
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
        #[qproperty(QString, spot, READ, WRITE = set_spot, NOTIFY = shown_changed)]
        #[qproperty(QString, state, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, title, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, text, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, details, READ, NOTIFY = shown_changed)]
        #[qproperty(QStringList, notes, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, folder, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, name, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, change, READ, NOTIFY = shown_changed)]
        #[qproperty(QStringList, parts, READ, NOTIFY = shown_changed)]
        #[qproperty(i32, part, READ, NOTIFY = shown_changed)]
        #[qproperty(i32, digits, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, choosable, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, side_by_side, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, hide_whitespace, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, wraps, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, marks, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, whole, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, expandable, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, selecting, READ, NOTIFY = shown_changed)]
        #[qproperty(i32, found, READ, NOTIFY = shown_changed)]
        #[qproperty(i32, found_at, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, found_more, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, answered, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, old_picture, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, new_picture, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, old_size, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, new_size, READ, NOTIFY = shown_changed)]
        type DiffList = super::DiffListRust;

        /// Something of it is another than before.
        #[qsignal]
        fn shown_changed(self: Pin<&mut DiffList>);

        /// The view is to show this row: in the middle, or as the first one.
        #[qsignal]
        fn go_to(self: Pin<&mut DiffList>, row: i32, centred: bool);

        /// Where the diff stands.
        fn set_spot(self: Pin<&mut DiffList>, spot: &QString);

        /// The settings of every diff. `top` is the first row in sight, which stays there.
        #[qinvokable]
        fn show_side_by_side(self: Pin<&mut DiffList>, is_on: bool, top: i32);

        /// Changes of nothing but whitespace are shown or hidden, in every diff.
        #[qinvokable]
        fn show_whitespace(self: &DiffList, is_shown: bool);

        /// Long lines go on in the next row, in every diff.
        #[qinvokable]
        fn wrap_lines(self: &DiffList, is_on: bool);

        /// Shows all of the file, or only what changed.
        #[qinvokable]
        fn show_whole(self: Pin<&mut DiffList>, is_on: bool, top: i32);

        /// Shows one of the two diffs of a file that became something else.
        #[qinvokable]
        fn show_part(self: Pin<&mut DiffList>, part: i32);

        /// Shows a large one.
        #[qinvokable]
        fn show_anyway(self: Pin<&mut DiffList>);

        /// Reads it again, after something went wrong.
        #[qinvokable]
        fn read_again(self: Pin<&mut DiffList>);

        /// Gets contents that are not here yet from the remote, and shows them.
        #[qinvokable]
        fn get_contents(self: Pin<&mut DiffList>);

        /// Shows more of what is hidden at the head in this row: "down", "up" or "all".
        #[qinvokable]
        fn expand(self: Pin<&mut DiffList>, row: i32, how: &QString);

        /// Chooses lines for the commit: from where the button went down to where it is let go. `column` is 1 for the right side. False if there is
        /// nothing to choose.
        #[qinvokable]
        fn begin_choice(self: Pin<&mut DiffList>, row: i32, column: i32) -> bool;

        /// The pointer is at this row now.
        #[qinvokable]
        fn move_choice(self: Pin<&mut DiffList>, row: i32);

        /// The button is let go: what was passed is chosen.
        #[qinvokable]
        fn end_choice(self: Pin<&mut DiffList>);

        /// Nothing is chosen after all.
        #[qinvokable]
        fn drop_choice(self: Pin<&mut DiffList>);

        /// Chooses the line of a row or takes it out; `hunk` for all of its hunk.
        #[qinvokable]
        fn toggle(self: Pin<&mut DiffList>, row: i32, hunk: bool);

        /// Discards the change of a row, or of all its hunk, after a question.
        #[qinvokable]
        fn discard(self: &DiffList, row: i32, hunk: bool);

        /// Selects text: from here, or with `goes_on` from where it began to here.
        #[qinvokable]
        fn select(self: Pin<&mut DiffList>, row: i32, place: i32, column: i32, goes_on: bool);

        /// Selects the word at a place.
        #[qinvokable]
        fn select_word(self: Pin<&mut DiffList>, row: i32, place: i32, column: i32);

        /// Selects whole rows, for the keyboard.
        #[qinvokable]
        fn select_rows(self: Pin<&mut DiffList>, from: i32, to: i32, column: i32);

        /// Selects everything in the column.
        #[qinvokable]
        fn select_all(self: Pin<&mut DiffList>);

        /// False if nothing was selected.
        #[qinvokable]
        fn select_nothing(self: Pin<&mut DiffList>) -> bool;

        /// Copies what is selected.
        #[qinvokable]
        fn copy(self: Pin<&mut DiffList>);

        /// Finds text in the rows; `top` is where to begin. An empty one ends the search.
        #[qinvokable]
        fn search(self: Pin<&mut DiffList>, text: &QString, top: i32);

        /// Goes to the next one that was found, or to the one before.
        #[qinvokable]
        fn search_on(self: Pin<&mut DiffList>, is_forward: bool);
    }

    unsafe extern "RustQt" {
        #[inherit]
        #[cxx_name = "beginInsertRows"]
        unsafe fn begin_insert_rows(self: Pin<&mut DiffList>, parent: &QModelIndex, first: i32, last: i32);

        #[inherit]
        #[cxx_name = "endInsertRows"]
        fn end_insert_rows(self: Pin<&mut DiffList>);

        #[inherit]
        #[cxx_name = "beginResetModel"]
        unsafe fn begin_reset_model(self: Pin<&mut DiffList>);

        #[inherit]
        #[cxx_name = "endResetModel"]
        fn end_reset_model(self: Pin<&mut DiffList>);

        #[inherit]
        fn index(self: &DiffList, row: i32, column: i32, parent: &QModelIndex) -> QModelIndex;

        #[inherit]
        #[qsignal]
        #[cxx_name = "dataChanged"]
        fn data_changed(self: Pin<&mut DiffList>, first: &QModelIndex, last: &QModelIndex, roles: &QVector_i32);
    }

    extern "RustQt" {
        #[qinvokable]
        #[cxx_override]
        fn data(self: &DiffList, index: &QModelIndex, role: i32) -> QVariant;

        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "roleNames"]
        fn role_names(self: &DiffList) -> QHash_i32_QByteArray;

        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "rowCount"]
        fn row_count(self: &DiffList, parent: &QModelIndex) -> i32;
    }

    impl cxx_qt::Threading for DiffList {}
    impl cxx_qt::Initialize for DiffList {}
}

const ROLES: [&str; 24] = [
    "heading",
    "hidden",
    "opens",
    "head",
    "change",
    "oldNumber",
    "newNumber",
    "code",
    "runs",
    "picked",
    "from",
    "to",
    "letters",
    "otherChange",
    "otherNumber",
    "otherCode",
    "otherRuns",
    "otherPicked",
    "otherFrom",
    "otherTo",
    "otherLetters",
    "bar",
    "spoken",
    "columns",
];
/// What changes with what is chosen, selected and found.
const OF_CHOICE: &[&str] = &["picked", "otherPicked", "bar", "spoken"];
const OF_SELECTION: &[&str] = &["from", "to", "otherFrom", "otherTo"];
const OF_SEARCH: &[&str] = &["runs", "otherRuns"];

/// Behind [`qobject::DiffList`].
#[derive(Default)]
#[allow(clippy::struct_excessive_bools, reason = "each is a property of the object")]
pub struct DiffListRust {
    /// Which place it is: "changes", "history" or "preview".
    spot: QString,
    /// "nothing", "loading", "text", "words", "picture", "large", "missing" or "failed".
    state: QString,
    title: QString,
    text: QString,
    details: QString,
    notes: QStringList,
    folder: QString,
    name: QString,
    change: QString,
    /// A file that became something else has two diffs.
    parts: QStringList,
    part: i32,
    /// How many digits the longest number of a line has.
    digits: i32,
    choosable: bool,
    side_by_side: bool,
    hide_whitespace: bool,
    wraps: bool,
    /// Check marks beside the chosen lines: a setting.
    marks: bool,
    /// All of the file is shown.
    whole: bool,
    expandable: bool,
    /// Text is selected.
    selecting: bool,
    found: i32,
    /// From 1; 0 for none.
    found_at: i32,
    found_more: bool,
    /// What was found is known: the search is over, in the file that is shown.
    answered: bool,
    /// Names of the image provider "changed"; empty for a side without the file.
    old_picture: QString,
    new_picture: QString,
    old_size: QString,
    new_size: QString,
    place: Option<Spot>,
    target: Option<Target>,
    /// As it was asked for last.
    wish: Option<DiffWish>,
    anyway: bool,
    /// The one that is shown is the sheet's own.
    views: Vec<Arc<DiffView>>,
    sheet: Option<Sheet<DiffView>>,
    /// How many rows Qt knows of.
    rows: usize,
    /// What is searched for.
    wanted: String,
    held: Vec<Held>,
    reading: Asking,
    drawing: Asking,
    searching: Asking,
    copying: Asking,
}

impl DiffListRust {
    /// Changes the rows of the sheet. The part among the views is the same diff: it is let go meanwhile, or all of it would be copied for the change.
    fn alone<R>(&mut self, change: impl FnOnce(&mut Sheet<DiffView>) -> R) -> Option<R> {
        let sheet = self.sheet.as_mut()?;
        let part = index(self.part);
        let is_there = part < self.views.len();
        if is_there {
            drop(self.views.remove(part));
        }
        let result = change(sheet);
        if is_there {
            self.views.insert(part, Arc::clone(sheet.source()));
        }
        Some(result)
    }
}

/// What can be opened at the head of a hunk, as QML has it.
fn opens(shown: &RowShown) -> &'static str {
    match *shown {
        RowShown::Head { hidden: Some(1..=MORE), .. } => "all",
        RowShown::Head { hidden: Some(1..), hunk: Some(_), gap: 1.., .. } => "both",
        RowShown::Head { hidden: Some(1..), hunk: Some(_), .. } => "up",
        RowShown::Head { hidden: Some(1..), .. } => "down",
        _ => "",
    }
}

/// How many letters wide a text is at most: those of some scripts take the room of two.
fn letters(text: &str) -> i32 {
    text.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).fold(0, i32::saturating_add)
}

fn cell(sheet: &Sheet<DiffView>, row: usize, role: &str) -> QVariant {
    let Some(shown) = sheet.row(row) else { return QVariant::default() };
    let (column, role) = match role {
        "otherChange" => (1, "change"),
        "otherCode" => (1, "code"),
        "otherRuns" => (1, "runs"),
        "otherPicked" => (1, "picked"),
        "otherFrom" => (1, "from"),
        "otherTo" => (1, "to"),
        "otherLetters" => (1, "letters"),
        role => (0, role),
    };
    let line = shown.line(column);
    match role {
        "head" => QVariant::from(&matches!(*shown, RowShown::Head { .. })),
        "columns" => QVariant::from(&if matches!(*shown, RowShown::Two(..)) { 2 } else { 1 }),
        "heading" => match &*shown {
            RowShown::Head { heading, .. } => text(heading),
            _ => text(""),
        },
        "hidden" => match *shown {
            RowShown::Head { hidden, .. } => text(&diff::hidden_words(hidden)),
            _ => text(""),
        },
        "opens" => text(opens(&shown)),
        // Empty for a side that has nothing here.
        "change" => text(line.map_or("", |line| match line.cell.kind {
            LineKind::Context => "same",
            LineKind::Added => "added",
            LineKind::Deleted => "deleted",
        })),
        "oldNumber" => QVariant::from(&diff::numbers(&shown, 0).0),
        "newNumber" => QVariant::from(&diff::numbers(&shown, 0).1),
        "otherNumber" => QVariant::from(&diff::numbers(&shown, 1).1),
        "code" => text(line.map_or("", |line| line.text.as_str())),
        "runs" => QVariant::from(&sheet.runs(row, &shown, column).into_iter().collect::<QList<i32>>()),
        "picked" => QVariant::from(&(sheet.pick(row, &shown, column) as i32)),
        "from" => QVariant::from(&sheet.selection(row, &shown, column).0),
        "to" => QVariant::from(&sheet.selection(row, &shown, column).1),
        "letters" => QVariant::from(&line.map_or(0, |line| letters(&line.text))),
        "bar" => QVariant::from(&(sheet.bar(&shown) as i32)),
        "spoken" => text(&sheet.spoken(row)),
        _ => QVariant::default(),
    }
}

/// How every diff is wanted: the settings.
fn wish(anyway: bool) -> DiffWish {
    let settings = desk::settings();
    DiffWish {
        look: DiffLook {
            view: if settings.diffs.side_by_side { View::SideBySide } else { View::Unified },
            tab_width: settings.appearance.tab_width.letters().into(),
        },
        hide_whitespace: settings.diffs.hide_whitespace,
        anyway,
    }
}

/// Gives a diff another look.
fn wear(view: &mut DiffView, look: DiffLook) {
    view.set_view(look.view);
    view.set_tab_width(look.tab_width);
}

/// What `StateMark` calls it.
fn change_name(kind: ChangeKind) -> &'static str {
    match kind {
        ChangeKind::Modified | ChangeKind::TypeChanged => "modified",
        ChangeKind::Added | ChangeKind::Copied => "added",
        ChangeKind::Deleted => "deleted",
        ChangeKind::Renamed => "renamed",
        ChangeKind::Conflicted => "conflicted",
    }
}

fn index(number: i32) -> usize {
    usize::try_from(number).unwrap_or(0)
}

fn signed(number: usize) -> i32 {
    i32::try_from(number).unwrap_or(i32::MAX)
}

/// How many digits the numbers of the lines have.
fn digits(sheet: &Sheet<DiffView>) -> i32 {
    let of_hunks = match &sheet.source().file().content {
        DiffContent::Text { hunks, .. } => {
            hunks.last().map_or(0, |hunk| (hunk.old.0.saturating_add(hunk.old.1)).max(hunk.new.0.saturating_add(hunk.new.1)))
        }
        _ => 0,
    };
    let last = sheet.count().checked_sub(1).and_then(|last| sheet.row(last));
    let of_rows = last.map_or(0, |row| (0..2).map(|column| diff::numbers(&row, column)).map(|(old, new)| old.max(new)).max().unwrap_or(0));
    signed(of_hunks.max(u32::try_from(of_rows).unwrap_or(0)).to_string().len())
}

impl qobject::DiffList {
    // --- Qt's model ----------------------------------------------------------------------------------------------------------------------------

    fn data(&self, index: &QModelIndex, role: i32) -> QVariant {
        let role = usize::try_from(role - FIRST_ROLE).ok().and_then(|role| ROLES.get(role));
        let row = usize::try_from(index.row()).ok();
        match (&self.sheet, row, role) {
            (Some(sheet), Some(row), Some(role)) => cell(sheet, row, role),
            _ => QVariant::default(),
        }
    }

    fn role_names(&self) -> QHash<QHashPair_i32_QByteArray> {
        role_names(&ROLES)
    }

    fn row_count(&self, parent: &QModelIndex) -> i32 {
        if parent.is_valid() { 0 } else { signed(self.rows) }
    }

    /// These roles of the rows are others now. Only the rows that are on the screen are asked for them.
    fn touched(mut self: Pin<&mut Self>, roles: &[&str]) {
        if self.rows == 0 {
            return;
        }
        let root = QModelIndex::default();
        let (first, last) = (self.index(0, 0, &root), self.index(signed(self.rows - 1), 0, &root));
        let mut numbers = QVector::<i32>::default();
        for (number, _) in (FIRST_ROLE..).zip(ROLES).filter(|(_, role)| roles.contains(role)) {
            numbers.append(number);
        }
        self.as_mut().data_changed(&first, &last, &numbers);
    }

    /// Puts other rows in the place of all that are there. `change` does it.
    fn replace(mut self: Pin<&mut Self>, change: impl FnOnce(&mut DiffListRust)) {
        // SAFETY: the rows are others only between the two calls.
        unsafe { self.as_mut().begin_reset_model() };
        {
            let mut this = self.as_mut().rust_mut();
            change(&mut this);
            let rows = this.sheet.as_ref().map_or(0, Sheet::count);
            this.rows = rows;
        }
        self.end_reset_model();
    }

    // --- What is shown -------------------------------------------------------------------------------------------------------------------------

    fn set_spot(mut self: Pin<&mut Self>, spot: &QString) {
        let place = Spot::named(&spot.to_string());
        if place.is_none() {
            tracing::error!("a diff stands in a place that is not known");
        }
        self.as_mut().rust_mut().spot = spot.clone();
        self.as_mut().rust_mut().place = place;
        self.look_at_target();
    }

    /// Another file is looked at, or this one has to be read again.
    fn look_at_target(mut self: Pin<&mut Self>) {
        let target = self.place.and_then(diff::target);
        let is_same = matches!((&self.target, &target), (Some(old), Some(new)) if old.is_same(new));
        {
            let mut this = self.as_mut().rust_mut();
            let (folder, name) =
                target.as_ref().map_or_else(Default::default, |target| (target.file.path.folder(), target.file.path.file_name()));
            (this.folder, this.name) = (QString::from(&folder), QString::from(&name));
            this.change = QString::from(target.as_ref().map_or("", |target| change_name(target.file.kind)));
            if !is_same {
                (this.anyway, this.whole, this.part) = (false, false, 0);
                // What is searched for is looked for in the next file too, when it is here.
                this.searching.forget();
            }
            this.target = target;
        }
        if !is_same {
            let state = if self.target.is_some() { State::Loading } else { State::Nothing };
            self.as_mut().replace(|this| {
                this.sheet = None;
                this.views.clear();
                this.held.clear();
            });
            self.as_mut().say(About { state, ..About::default() });
        }
        self.read();
    }

    #[allow(clippy::needless_pass_by_value, reason = "it is said once, and then it is gone")]
    fn say(mut self: Pin<&mut Self>, about: About) {
        {
            let mut this = self.as_mut().rust_mut();
            this.state = QString::from(about.state.name());
            this.title = QString::from(&about.title);
            this.text = QString::from(&about.text);
            this.details = QString::from(&about.details);
            this.notes = texts(about.notes.iter().map(String::as_str));
        }
        self.tell();
    }

    /// Works out what follows from the sheet, and tells QML.
    fn tell(mut self: Pin<&mut Self>) {
        {
            let settings = desk::settings();
            let mut this = self.as_mut().rust_mut();
            let this = &mut *this;
            this.side_by_side = settings.diffs.side_by_side;
            this.hide_whitespace = settings.diffs.hide_whitespace;
            this.wraps = settings.diffs.wrap_lines;
            this.marks = settings.accessibility.marks_in_diff;
            this.choosable = this.sheet.as_ref().is_some_and(Sheet::has_choice);
            this.selecting = this.sheet.as_ref().is_some_and(Sheet::has_selection);
            this.digits = this.sheet.as_ref().map_or(1, digits);
            this.expandable =
                this.target.as_ref().is_some_and(|target| !matches!(target.file.kind, ChangeKind::Added | ChangeKind::Deleted))
                    && this.rows > 0;
            let (found, at, more) = this.sheet.as_ref().map_or((0, 0, false), Sheet::found);
            (this.found, this.found_at, this.found_more) = (signed(found), signed(at), more);
            this.answered &= this.sheet.is_some();
            this.parts = if this.views.len() > 1 { texts(["Before", "After"]) } else { QStringList::default() };
            if this.held.is_empty() {
                (this.old_picture, this.new_picture) = (QString::default(), QString::default());
            }
        }
        self.shown_changed();
    }

    fn read(mut self: Pin<&mut Self>) {
        let Some(target) = self.target.clone() else {
            let mut this = self.as_mut().rust_mut();
            this.reading.forget();
            this.drawing.forget();
            return;
        };
        let wish = wish(self.anyway);
        self.as_mut().rust_mut().wish = Some(wish);
        let thread = self.qt_thread();
        let question = async move { target.repo.diff(&target.compared, &target.file, wish).await };
        self.as_mut().rust_mut().reading.ask(thread, question, move |object, answer| object.arrived(wish.look, answer));
    }

    /// `asked`: how it was to look when it was asked for.
    fn arrived(mut self: Pin<&mut Self>, asked: DiffLook, answer: Result<Vec<DiffView>, Failure>) {
        match answer {
            Ok(mut views) => {
                // The settings can be others since then.
                let now = self.wish.map_or(asked, |wish| wish.look);
                if now != asked {
                    for view in &mut views {
                        wear(view, now);
                    }
                }
                self.as_mut().rust_mut().views = views.into_iter().map(Arc::new).collect();
                self.show_view();
            }
            Err(failure) => {
                self.as_mut().replace(|this| {
                    this.sheet = None;
                    this.views.clear();
                });
                self.say(diff::failed(&failure));
            }
        }
    }

    /// Shows the diff that was read, and stays at its place if it is the same file as before.
    fn show_view(mut self: Pin<&mut Self>) {
        let is_hiding = self.wish.is_some_and(|wish| wish.hide_whitespace);
        let part = index(self.part).min(self.views.len().saturating_sub(1));
        self.as_mut().rust_mut().part = signed(part);
        let Some(view) = self.views.get(part).cloned() else {
            self.as_mut().replace(|this| this.sheet = None);
            self.say(diff::no_diff(is_hiding));
            return;
        };
        let about = diff::about(&view, is_hiding);
        // What was chosen in another file, or by a click, needs no other rows.
        let is_known = self.sheet.as_ref().is_some_and(|sheet| sheet.source().file() == view.file());
        let is_first = self.sheet.is_none();
        drop(view);
        if !is_known {
            let is_whole = self.whole;
            let has_rows = about.state == State::Text;
            self.as_mut().replace(|this| {
                this.sheet = None;
                if let Some(view) = this.views.get_mut(part).filter(|_| has_rows) {
                    // Nobody else has it now, so nothing is copied for it.
                    Arc::make_mut(view).expand_all(is_whole);
                    this.sheet = Some(Sheet::new(Arc::clone(view)));
                }
            });
        }
        if about.state == State::Picture {
            self.as_mut().read_pictures();
        } else {
            let mut this = self.as_mut().rust_mut();
            this.drawing.forget();
            this.held.clear();
        }
        self.as_mut().look_at_choice();
        self.as_mut().say(about);
        if !is_known && !self.wanted.is_empty() {
            // In another file the search goes to the first place.
            self.search_again(0, is_first);
        }
    }

    fn read_pictures(mut self: Pin<&mut Self>) {
        let Some(target) = self.target.clone() else { return };
        let thread = self.qt_thread();
        let question = async move { target.repo.pictures(&target.compared, &target.file).await };
        self.as_mut().rust_mut().drawing.ask(thread, question, |mut object, answer: Result<Pictures, Failure>| match answer {
            Ok(pictures) => {
                let size = |bytes: &Option<Vec<u8>>| {
                    bytes.as_ref().map(|bytes| diff::size(u64::try_from(bytes.len()).unwrap_or(u64::MAX))).unwrap_or_default()
                };
                let mut this = object.as_mut().rust_mut();
                (this.old_size, this.new_size) = (QString::from(&size(&pictures.old)), QString::from(&size(&pictures.new)));
                let (old, new) = (pictures.old.map(Held::new), pictures.new.map(Held::new));
                let name = |held: &Option<Held>| QString::from(&held.as_ref().map(Held::name).unwrap_or_default());
                (this.old_picture, this.new_picture) = (name(&old), name(&new));
                this.held = old.into_iter().chain(new).collect();
                object.shown_changed();
            }
            Err(failure) => object.say(diff::failed(&failure)),
        });
    }

    // --- How it is shown -----------------------------------------------------------------------------------------------------------------------

    /// The settings may be others.
    fn look_at_settings(mut self: Pin<&mut Self>, top: i32) {
        let now = wish(self.anyway);
        let Some(before) = self.wish.filter(|before| *before != now) else {
            self.tell();
            return;
        };
        // One that is being read gets the look when it arrives.
        self.as_mut().rust_mut().wish = Some(now);
        if before.look != now.look {
            self.as_mut().lay_out(top, |view| wear(view, now.look));
        }
        if before.hide_whitespace != now.hide_whitespace {
            self.as_mut().read();
        }
        self.tell();
    }

    /// Lays the rows out anew; the line that is at the top of the view stays there.
    fn lay_out(mut self: Pin<&mut Self>, top: i32, change: impl Fn(&mut DiffView)) {
        let Some(anchor) = self.sheet.as_ref().map(|sheet| sheet.anchor(index(top))) else {
            // The other part can have rows, even if this one has none.
            self.as_mut().rust_mut().views.iter_mut().for_each(|view| change(Arc::make_mut(view)));
            return;
        };
        self.as_mut().replace(|this| {
            this.alone(|sheet| sheet.lay_out(&change));
            // Of the other part, for when the parts are changed.
            let shown = index(this.part);
            for (_, view) in this.views.iter_mut().enumerate().filter(|(part, _)| *part != shown) {
                change(Arc::make_mut(view));
            }
        });
        let row = anchor.and_then(|(hunk, line)| self.sheet.as_ref()?.source().row_of(hunk, line));
        if let Some(row) = row.filter(|_| top > 0) {
            self.as_mut().go_to(signed(row), false);
        }
        self.search_again(top, false);
    }

    fn show_side_by_side(mut self: Pin<&mut Self>, is_on: bool, top: i32) {
        desk::change_settings(|settings| settings.diffs.side_by_side = is_on);
        // Here with the place; what comes from the desk then finds nothing to do.
        self.as_mut().look_at_settings(top);
    }

    fn show_whitespace(&self, is_shown: bool) {
        desk::change_settings(|settings| settings.diffs.hide_whitespace = !is_shown);
    }

    fn wrap_lines(&self, is_on: bool) {
        desk::change_settings(|settings| settings.diffs.wrap_lines = is_on);
    }

    fn show_whole(mut self: Pin<&mut Self>, is_on: bool, top: i32) {
        self.as_mut().rust_mut().whole = is_on;
        self.as_mut().lay_out(top, |view| view.expand_all(is_on));
        self.tell();
    }

    fn show_part(mut self: Pin<&mut Self>, part: i32) {
        self.as_mut().rust_mut().part = part;
        self.show_view();
    }

    fn show_anyway(mut self: Pin<&mut Self>) {
        self.as_mut().rust_mut().anyway = true;
        self.read_again();
    }

    fn read_again(mut self: Pin<&mut Self>) {
        self.as_mut().say(About { state: State::Loading, ..About::default() });
        self.read();
    }

    fn get_contents(self: Pin<&mut Self>) {
        let Some(target) = self.target.clone() else { return };
        let thread = self.qt_thread();
        let command = Command::BringContents(target.compared.clone(), target.file.clone());
        doing::run_then(target.repo.clone(), command, move |is_done| {
            let _ = thread.queue(move |object| {
                if is_done && object.target.as_ref().is_some_and(|now| now.is_same(&target)) {
                    object.read_again();
                }
            });
        });
    }

    fn expand(mut self: Pin<&mut Self>, row: i32, how: &QString) {
        let how = match how.to_string().as_str() {
            "down" => Expand::Down(MORE),
            "up" => Expand::Up(MORE),
            _ => Expand::All,
        };
        let Some(change) = self.as_mut().rust_mut().alone(|sheet| sheet.expand(index(row), how)).flatten() else { return };
        let root = QModelIndex::default();
        let (at, count) = match change {
            Change::Insert { at, count } => (at, count),
            Change::InsertBehind { row, count } => (row + 1, count),
        };
        if count > 0 {
            // SAFETY: `rows` is what Qt was told, and grows by exactly this between the two calls.
            unsafe { self.as_mut().begin_insert_rows(&root, signed(at), signed(at + count - 1)) };
            self.as_mut().rust_mut().rows += count;
            self.as_mut().end_insert_rows();
        }
        if let Change::InsertBehind { .. } = change {
            let head = self.index(row, 0, &root);
            self.as_mut().data_changed(&head, &head, &QVector::default());
        }
        self.as_mut().touched(OF_SELECTION);
        self.as_mut().search_again(row, false);
        self.tell();
    }

    // --- Choosing ------------------------------------------------------------------------------------------------------------------------------

    /// Asks the core what is chosen.
    fn look_at_choice(mut self: Pin<&mut Self>) {
        let chosen = match (self.place, &self.target, &self.sheet) {
            (Some(Spot::Changes), Some(target), Some(sheet))
                if target.compared == Compared::WorkingTree && sheet.source().has_lines_to_choose() && !wish(false).hide_whitespace =>
            {
                Some(target.repo.chosen_lines(sheet.source()))
            }
            _ => None,
        };
        if self.as_mut().rust_mut().sheet.as_mut().is_some_and(|sheet| sheet.set_chosen(chosen)) {
            self.touched(OF_CHOICE);
        }
    }

    fn choose(mut self: Pin<&mut Self>, choice: Option<Choice>) {
        if let (Some((hunks, is_in)), Some(target), Some(sheet)) = (choice, &self.target, &self.sheet) {
            for (hunk, lines) in &hunks {
                target.repo.choose_lines(sheet.source(), *hunk, lines, is_in);
            }
        }
        self.as_mut().look_at_choice();
        self.touched(OF_CHOICE);
    }

    fn begin_choice(mut self: Pin<&mut Self>, row: i32, column: i32) -> bool {
        let has_begun = self.as_mut().rust_mut().sheet.as_mut().is_some_and(|sheet| sheet.begin_choice(index(row), index(column)));
        if has_begun {
            self.touched(OF_CHOICE);
        }
        has_begun
    }

    fn move_choice(mut self: Pin<&mut Self>, row: i32) {
        if self.as_mut().rust_mut().sheet.as_mut().is_some_and(|sheet| sheet.move_choice(index(row))) {
            self.touched(OF_CHOICE);
        }
    }

    fn end_choice(mut self: Pin<&mut Self>) {
        let choice = self.as_mut().rust_mut().sheet.as_mut().and_then(Sheet::end_choice);
        self.choose(choice);
    }

    fn drop_choice(mut self: Pin<&mut Self>) {
        if self.as_mut().rust_mut().sheet.as_mut().is_some_and(Sheet::drop_choice) {
            self.touched(OF_CHOICE);
        }
    }

    fn toggle(self: Pin<&mut Self>, row: i32, hunk: bool) {
        let choice = self.sheet.as_ref().and_then(|sheet| if hunk { sheet.toggle_hunk(index(row)) } else { sheet.toggle_row(index(row)) });
        self.choose(choice);
    }

    fn discard(&self, row: i32, hunk: bool) {
        let (Some(target), Some(sheet)) = (self.target.as_ref().filter(|_| self.choosable), &self.sheet) else { return };
        // Which lines they are is the same question as for the commit; whether they are in it counts for nothing here.
        let choice = if hunk { sheet.toggle_hunk(index(row)) } else { sheet.toggle_row(index(row)) };
        if let Some((picked, _)) = choice {
            changing::discard_lines(target.repo.clone(), sheet.source(), picked);
        }
    }

    // --- Text ----------------------------------------------------------------------------------------------------------------------------------

    fn change_selection<R: Default>(mut self: Pin<&mut Self>, change: impl FnOnce(&mut Sheet<DiffView>) -> R) -> R {
        let result = self.as_mut().rust_mut().sheet.as_mut().map(change).unwrap_or_default();
        self.as_mut().touched(OF_SELECTION);
        let is_selecting = self.sheet.as_ref().is_some_and(Sheet::has_selection);
        if is_selecting != self.selecting {
            self.as_mut().rust_mut().selecting = is_selecting;
            self.shown_changed();
        }
        result
    }

    fn select(self: Pin<&mut Self>, row: i32, place: i32, column: i32, goes_on: bool) {
        self.change_selection(|sheet| sheet.select(index(row), index(place), index(column), goes_on));
    }

    fn select_word(self: Pin<&mut Self>, row: i32, place: i32, column: i32) {
        self.change_selection(|sheet| sheet.select_word(index(row), index(place), index(column)));
    }

    fn select_rows(self: Pin<&mut Self>, from: i32, to: i32, column: i32) {
        self.change_selection(|sheet| sheet.select_rows(index(from), index(to), index(column)));
    }

    fn select_all(self: Pin<&mut Self>) {
        self.change_selection(Sheet::select_all);
    }

    fn select_nothing(self: Pin<&mut Self>) -> bool {
        self.change_selection(Sheet::select_nothing)
    }

    fn copy(mut self: Pin<&mut Self>) {
        let Some(copying) = self.sheet.as_ref().and_then(Sheet::copying) else { return };
        let thread = self.qt_thread();
        let question = async move { tokio::task::spawn_blocking(move || copying.text()).await };
        self.as_mut().rust_mut().copying.ask(thread, question, |_, text| match text {
            Ok(Some(text)) => super::shell::qobject::copy_text(&QString::from(&text)),
            Ok(None) => notices::trouble("Nothing was copied", "A line of it is longer than 16 MB. The whole file opens in your editor."),
            Err(error) => tracing::error!(%error, "nothing was copied"),
        });
    }

    fn search(mut self: Pin<&mut Self>, text: &QString, top: i32) {
        self.as_mut().rust_mut().wanted = text.to_string();
        self.search_again(top, true);
    }

    /// Finds it in the rows as they are now. `goes_there` moves the view to the first one.
    fn search_again(mut self: Pin<&mut Self>, top: i32, goes_there: bool) {
        let (Some(view), false) = (self.sheet.as_ref().map(|sheet| sheet.source().clone()), self.wanted.is_empty()) else {
            self.as_mut().rust_mut().searching.forget();
            self.as_mut().rust_mut().answered = false;
            self.take_found(Matches::default(), top, false);
            return;
        };
        if self.answered {
            self.as_mut().rust_mut().answered = false;
            self.as_mut().shown_changed();
        }
        let (wanted, thread) = (self.wanted.clone(), self.qt_thread());
        let question = async move { tokio::task::spawn_blocking(move || view.search(&wanted)).await };
        self.as_mut().rust_mut().searching.ask(thread, question, move |mut object, found| match found {
            Ok(found) => {
                object.as_mut().rust_mut().answered = true;
                object.take_found(found, top, goes_there);
            }
            Err(error) => tracing::error!(%error, "the search fell over"),
        });
    }

    fn take_found(mut self: Pin<&mut Self>, found: Matches, top: i32, goes_there: bool) {
        let row = self.as_mut().rust_mut().sheet.as_mut().and_then(|sheet| sheet.set_found(found, index(top)));
        self.as_mut().touched(OF_SEARCH);
        self.as_mut().tell();
        if let Some(row) = row.filter(|_| goes_there) {
            self.go_to(signed(row), true);
        }
    }

    fn search_on(mut self: Pin<&mut Self>, is_forward: bool) {
        let Some(row) = self.as_mut().rust_mut().sheet.as_mut().and_then(|sheet| sheet.go_on(is_forward)) else { return };
        self.as_mut().touched(OF_SEARCH);
        self.as_mut().tell();
        self.go_to(signed(row), true);
    }
}

impl cxx_qt::Initialize for qobject::DiffList {
    fn initialize(mut self: Pin<&mut Self>) {
        diff::news().listen(self.qt_thread(), |object, spot| {
            if object.place == Some(spot) {
                object.look_at_target();
            }
        });
        desk::news().listen(self.qt_thread(), |object, news| {
            if news == News::Look {
                object.look_at_settings(0);
            }
        });
        // A file that is taken out of the commit in the list takes its lines with it.
        open::events().listen(self.qt_thread(), |object, event| {
            if matches!(event, Event::Changed(id, Part::Status) if object.target.as_ref().is_some_and(|target| target.repo.id() == id)) {
                object.look_at_choice();
            }
        });
        self.as_mut().say(About::default());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(hunk: Option<usize>, gap: usize, hidden: Option<u32>) -> &'static str {
        opens(&RowShown::Head { hunk, gap, hidden, heading: String::new() })
    }

    #[test]
    fn a_head_opens_where_there_is_something() {
        assert_eq!(head(Some(1), 1, Some(200)), "both");
        assert_eq!(head(Some(1), 1, Some(20)), "all");
        assert_eq!(head(Some(0), 0, Some(21)), "up", "nothing is above the first");
        assert_eq!(head(None, 3, Some(21)), "down");
        assert_eq!([head(Some(0), 0, Some(0)), head(None, 3, None)], ["", ""]);
    }

    #[test]
    fn wide_letters_have_room() {
        assert_eq!((letters("sail"), letters("帆船"), letters("")), (4, 4, 0));
    }
}
