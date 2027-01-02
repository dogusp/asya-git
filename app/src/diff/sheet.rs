//! The rows of a diff with what lies over them: what is chosen for the commit, what is selected to be copied, and what was found.

use std::{cell::RefCell, collections::HashMap, ops::Range, rc::Rc, sync::Arc};

use asya_for_git_core::{DiffPlace, DiffRow, DiffSide, DiffView, Expand, Match, Matches};
use asya_for_git_model::{DiffContent, LineKind, LineNumbers};

use super::drawn::{Line, RowShown, number};

/// So many rows are kept drawn. A screen has about a hundred.
const KEPT: usize = 600;
/// So many rows are copied in one piece.
const PIECE: usize = 1000;
/// How many lines more are shown by one click.
pub(crate) const MORE: u32 = 20;

/// What the rows come from: a [`DiffView`], or what a test has in its place.
pub(crate) trait Source: Clone {
    fn count(&self) -> usize;
    fn window(&self, from: usize, count: usize) -> Vec<DiffRow>;
    fn row_of(&self, hunk: usize, line: usize) -> Option<usize>;
    /// The changed lines of a hunk, in order, without anything being drawn.
    fn changed(&self, hunk: usize) -> Vec<(usize, LineKind)>;
    /// All of a line as it is in the file; none if it is too long for that.
    fn text_of(&self, place: Option<(usize, usize)>, numbers: LineNumbers) -> Option<String>;
    fn expand(&mut self, gap: usize, how: Expand) -> bool;
}

impl Source for DiffView {
    fn count(&self) -> usize {
        self.count()
    }

    fn window(&self, from: usize, count: usize) -> Vec<DiffRow> {
        self.window(from, count)
    }

    fn row_of(&self, hunk: usize, line: usize) -> Option<usize> {
        self.row_of(hunk, line)
    }

    fn changed(&self, hunk: usize) -> Vec<(usize, LineKind)> {
        let DiffContent::Text { hunks, .. } = &self.file().content else { return Vec::new() };
        let lines = hunks.get(hunk).map_or(&[][..], |hunk| &hunk.lines);
        lines.iter().map(|line| line.kind).enumerate().filter(|(_, kind)| *kind != LineKind::Context).collect()
    }

    fn text_of(&self, place: Option<(usize, usize)>, numbers: LineNumbers) -> Option<String> {
        self.text_of(place, numbers)
    }

    fn expand(&mut self, gap: usize, how: Expand) -> bool {
        self.expand(gap, how)
    }
}

/// Whether a line, or a hunk, goes into the commit. The numbers are what QML gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub(crate) enum Pick {
    /// There is no choice.
    None = 0,
    In = 1,
    Out = 2,
    /// Some lines of the hunk.
    Some = 3,
}

/// What a change of the rows is for the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Change {
    /// So many rows come at this place.
    Insert { at: usize, count: usize },
    /// The same, and the row before them is another one.
    InsertBehind { row: usize, count: usize },
}

/// Lines that are being chosen, until the button is let go.
#[derive(Debug, Clone, Copy)]
struct Drag {
    from: usize,
    to: usize,
    column: usize,
    is_in: bool,
}

/// The changed lines of each hunk, and whether they go into the commit.
pub(crate) type Choice = (Vec<(usize, Vec<usize>)>, bool);

/// A place in the text: a row, and the unit in its line.
type Place = (usize, usize);

/// Text from one place to another, whichever is first, in one column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Selected {
    from: Place,
    to: Place,
    column: usize,
}

impl Selected {
    fn ends(&self) -> (Place, Place) {
        (self.from.min(self.to), self.from.max(self.to))
    }
}

/// See the module.
pub(crate) struct Sheet<S> {
    source: Arc<S>,
    kept: RefCell<HashMap<usize, Rc<RowShown>>>,
    /// For each hunk the chosen lines, in order. None if lines can't be chosen.
    chosen: Option<Vec<Vec<usize>>>,
    /// For each hunk how many there are to choose.
    there: Vec<usize>,
    drag: Option<Drag>,
    selected: Option<Selected>,
    found: Matches,
    /// Which of them the search stands at.
    here: Option<usize>,
}

impl<S: Source> Sheet<S> {
    pub(crate) fn new(source: Arc<S>) -> Self {
        Self {
            source,
            kept: RefCell::default(),
            chosen: None,
            there: Vec::new(),
            drag: None,
            selected: None,
            found: Matches::default(),
            here: None,
        }
    }

    pub(crate) fn source(&self) -> &Arc<S> {
        &self.source
    }

    pub(crate) fn count(&self) -> usize {
        self.source.count()
    }

    /// Changes the rows as a whole. What was selected and found stood in the old ones.
    pub(crate) fn lay_out(&mut self, change: impl FnOnce(&mut S)) {
        change(Arc::make_mut(&mut self.source));
        self.rows_changed();
    }

    fn rows_changed(&mut self) {
        self.kept.borrow_mut().clear();
        (self.drag, self.selected, self.here) = (None, None, None);
        self.found = Matches::default();
    }

    /// The row as it is drawn.
    pub(crate) fn row(&self, row: usize) -> Option<Rc<RowShown>> {
        let mut kept = self.kept.borrow_mut();
        if let Some(known) = kept.get(&row) {
            return Some(Rc::clone(known));
        }
        let new = Rc::new(RowShown::from(self.source.window(row, 1).pop()?));
        if kept.len() >= KEPT {
            kept.clear();
        }
        kept.insert(row, Rc::clone(&new));
        Some(new)
    }

    /// A line of the diff that is in this row or under it, for finding the place again in other rows.
    pub(crate) fn anchor(&self, row: usize) -> Option<(usize, usize)> {
        (row..row.saturating_add(50).min(self.count())).find_map(|row| {
            let row = self.row(row)?;
            (0..2).find_map(|column| row.line(column)?.cell.place)
        })
    }

    /// Shows more of what is hidden. Gives what that is for the list; none if nothing changed.
    pub(crate) fn expand(&mut self, row: usize, how: Expand) -> Option<Change> {
        let RowShown::Head { gap, .. } = *self.row(row)? else { return None };
        let before = self.count();
        if !Arc::make_mut(&mut self.source).expand(gap, how) {
            return None;
        }
        self.rows_changed();
        let more = self.count() - before;
        // The head goes on standing where lines are still hidden: under those that came, or over them.
        let head = if matches!(how, Expand::Up(_)) { row } else { row + more };
        let is_there = matches!(self.row(head).as_deref(), Some(RowShown::Head { gap: own, .. }) if *own == gap);
        Some(match (is_there, how) {
            (true, Expand::Up(_)) => Change::Insert { at: row + 1, count: more },
            (true, _) => Change::Insert { at: row, count: more },
            (false, _) => Change::InsertBehind { row, count: more },
        })
    }

    // --- Choosing lines -------------------------------------------------------------------------------------------------------------------------

    /// These are chosen now; none if there is no choice. Gives whether that is another than before.
    pub(crate) fn set_chosen(&mut self, chosen: Option<Vec<Vec<usize>>>) -> bool {
        if self.chosen == chosen {
            return false;
        }
        if self.chosen.as_ref().map(Vec::len) != chosen.as_ref().map(Vec::len) {
            self.there = (0..chosen.as_ref().map_or(0, Vec::len)).map(|hunk| self.source.changed(hunk).len()).collect();
        }
        self.chosen = chosen;
        true
    }

    pub(crate) fn has_choice(&self) -> bool {
        self.chosen.is_some()
    }

    /// Whether the line of this row goes into the commit, as it will be when the button is let go.
    pub(crate) fn pick(&self, row: usize, shown: &RowShown, column: usize) -> Pick {
        let (Some(chosen), Some(line)) = (&self.chosen, shown.line(column)) else { return Pick::None };
        let Some((hunk, place)) = line.cell.place.filter(|_| line.cell.kind != LineKind::Context) else { return Pick::None };
        let is_in = match self.drag {
            Some(drag) if drag.covers(row, column) => drag.is_in,
            _ => chosen.get(hunk).is_some_and(|lines| lines.binary_search(&place).is_ok()),
        };
        if is_in { Pick::In } else { Pick::Out }
    }

    /// The bar of the hunk a row is in.
    pub(crate) fn bar(&self, shown: &RowShown) -> Pick {
        let Some((chosen, hunk)) = self.chosen.as_ref().zip(hunk_of(shown)) else { return Pick::None };
        match (chosen.get(hunk).map_or(0, Vec::len), self.there.get(hunk).copied().unwrap_or(0)) {
            (_, 0) => Pick::None,
            (0, _) => Pick::Out,
            (some, all) if some == all => Pick::In,
            _ => Pick::Some,
        }
    }

    /// Begins to choose, or to take out what is chosen, at a line.
    pub(crate) fn begin_choice(&mut self, row: usize, column: usize) -> bool {
        let Some(shown) = self.row(row) else { return false };
        let pick = self.pick(row, &shown, column);
        if pick == Pick::None {
            return false;
        }
        self.drag = Some(Drag { from: row, to: row, column, is_in: pick != Pick::In });
        true
    }

    /// The pointer is at this row now.
    pub(crate) fn move_choice(&mut self, row: usize) -> bool {
        let last = self.count().saturating_sub(1);
        let Some(drag) = self.drag.as_mut().filter(|drag| drag.to != row.min(last)) else { return false };
        drag.to = row.min(last);
        true
    }

    pub(crate) fn drop_choice(&mut self) -> bool {
        self.drag.take().is_some()
    }

    /// The button is let go: the lines of each hunk that were passed, and whether they go in.
    pub(crate) fn end_choice(&mut self) -> Option<Choice> {
        let drag = self.drag.take()?;
        let (from, to) = (drag.from.min(drag.to), drag.from.max(drag.to));
        let side =
            matches!(*self.row(drag.from)?, RowShown::Two(..)).then(|| if drag.column == 0 { LineKind::Deleted } else { LineKind::Added });
        Some((self.changed_lines(from..to + 1, side), drag.is_in))
    }

    /// The lines of a row for the keyboard, both of them if they are beside each other: in if one of them is out.
    pub(crate) fn toggle_row(&self, row: usize) -> Option<Choice> {
        let shown = self.row(row)?;
        let picks = [0, 1].map(|column| self.pick(row, &shown, column));
        if picks == [Pick::None; 2] {
            return None;
        }
        let cells = [0, 1].into_iter().filter(|column| picks[*column] != Pick::None).filter_map(|column| shown.line(column)?.cell.place);
        let places: Vec<(usize, usize)> = cells.collect();
        // Both lines of a row are of the same hunk.
        let hunk = places.first()?.0;
        Some((vec![(hunk, places.into_iter().map(|(_, line)| line).collect())], picks.contains(&Pick::Out)))
    }

    /// All lines of the hunk of a row: in unless all of them are in.
    pub(crate) fn toggle_hunk(&self, row: usize) -> Option<Choice> {
        let shown = self.row(row)?;
        let bar = self.bar(&shown);
        let hunk = hunk_of(&shown).filter(|_| bar != Pick::None)?;
        Some((vec![(hunk, self.source.changed(hunk).into_iter().map(|(line, _)| line).collect())], bar != Pick::In))
    }

    /// The changed lines that stand in these rows, by their hunks. `side`: only those of this kind, which beside each other have a column of their own.
    /// The rows can be many, so none of them is made for it: lines stand in the order of their rows, and the first and the last are searched for.
    fn changed_lines(&self, rows: Range<usize>, side: Option<LineKind>) -> Vec<(usize, Vec<usize>)> {
        let is_before = |hunk: usize, line: Option<&(usize, LineKind)>, row: usize| {
            line.and_then(|(line, _)| self.source.row_of(hunk, *line)).is_some_and(|own| own < row)
        };
        let hunks = self.there.len();
        // How many hunks begin before a row.
        let begun = |row: usize| first_not(hunks, |hunk| is_before(hunk, self.source.changed(hunk).first(), row));
        let (first, end) = (begun(rows.start + 1).saturating_sub(1), begun(rows.end));
        let lines_of = |hunk: usize| {
            let mut lines = self.source.changed(hunk);
            lines.retain(|(_, kind)| side.is_none_or(|side| *kind == side));
            // Between the first and the last one everything is passed.
            let from = if hunk == first { lines.partition_point(|line| is_before(hunk, Some(line), rows.start)) } else { 0 };
            let to = if hunk + 1 == end { lines.partition_point(|line| is_before(hunk, Some(line), rows.end)) } else { lines.len() };
            (hunk, lines.get(from..to).unwrap_or_default().iter().map(|(line, _)| *line).collect::<Vec<_>>())
        };
        (first..end).map(lines_of).filter(|(_, lines)| !lines.is_empty()).collect()
    }

    // --- Selecting text ------------------------------------------------------------------------------------------------------------------------

    /// Begins a selection, or moves its end if there is one and `goes_on`.
    pub(crate) fn select(&mut self, row: usize, unit: usize, column: usize, goes_on: bool) {
        let to = (row, unit);
        self.selected = Some(match self.selected.filter(|_| goes_on) {
            Some(selected) => Selected { to, ..selected },
            None => Selected { from: to, to, column },
        });
    }

    /// Whole rows, for the keyboard: from where it began to this one.
    pub(crate) fn select_rows(&mut self, from: usize, to: usize, column: usize) {
        let column = self.selected.map_or(column, |selected| selected.column);
        let (from, to) = if from <= to { ((from, 0), (to, usize::MAX)) } else { ((from, usize::MAX), (to, 0)) };
        self.selected = Some(Selected { from, to, column });
    }

    /// The word around a place.
    pub(crate) fn select_word(&mut self, row: usize, unit: usize, column: usize) {
        let Some(shown) = self.row(row) else { return };
        let Some(line) = shown.line(column) else { return };
        let is_word = |c: char| c.is_alphanumeric() || c == '_';
        let (mut at, mut from, mut inside) = (0, 0, false);
        let mut range = None;
        for c in line.cell.text.chars() {
            if is_word(c) != inside {
                (from, inside) = (at, is_word(c));
            }
            at += c.len_utf16();
            if inside && from <= unit && unit <= at {
                range = Some((from, at));
            } else if range.is_some() {
                break;
            }
        }
        if let Some((from, to)) = range {
            self.selected = Some(Selected { from: (row, from), to: (row, to), column });
        }
    }

    pub(crate) fn select_all(&mut self) {
        let column = self.selected.map_or(0, |selected| selected.column);
        self.selected = (self.count() > 0).then(|| Selected { from: (0, 0), to: (self.count() - 1, usize::MAX), column });
    }

    pub(crate) fn select_nothing(&mut self) -> bool {
        self.selected.take().is_some()
    }

    pub(crate) fn has_selection(&self) -> bool {
        self.selected.is_some_and(|selected| selected.from != selected.to)
    }

    /// From where to where the line of a row is selected. Twice the same for nothing.
    pub(crate) fn selection(&self, row: usize, shown: &RowShown, column: usize) -> (i32, i32) {
        let nothing = (0, 0);
        let (Some(selected), Some(line)) = (self.selected.filter(|selected| selected.column == column), shown.line(column)) else {
            return nothing;
        };
        part(&selected, row, line).map_or(nothing, |part| (number(part.start), number(part.end)))
    }

    /// What is selected, to be made into a text on another thread.
    pub(crate) fn copying(&self) -> Option<Copying<S>> {
        self.selected.filter(|_| self.has_selection()).map(|selected| Copying { source: Arc::clone(&self.source), selected })
    }

    // --- Finding -------------------------------------------------------------------------------------------------------------------------------

    /// This was found; the search stands at the first from `row` on. Gives its row.
    pub(crate) fn set_found(&mut self, found: Matches, row: usize) -> Option<usize> {
        let first = found.found.partition_point(|one| one.row < row);
        self.here = (!found.found.is_empty()).then_some(if first < found.found.len() { first } else { 0 });
        self.found = found;
        self.row_of_found()
    }

    /// Goes to the next one, or the one before, and around at the ends.
    pub(crate) fn go_on(&mut self, is_forward: bool) -> Option<usize> {
        let count = self.found.found.len();
        let here = self.here?;
        self.here = Some(if is_forward { (here + 1) % count } else { (here + count - 1) % count });
        self.row_of_found()
    }

    fn row_of_found(&self) -> Option<usize> {
        self.found.found.get(self.here?).map(|found| found.row)
    }

    /// How many there are, which one of them it is, from 1, and whether there are more that are not counted.
    pub(crate) fn found(&self) -> (usize, usize, bool) {
        (self.found.found.len(), self.here.map_or(0, |here| here + 1), self.found.more)
    }

    /// The coloured parts of a line, with what was found in it.
    pub(crate) fn runs(&self, row: usize, shown: &RowShown, column: usize) -> Vec<i32> {
        let Some(line) = shown.line(column) else { return Vec::new() };
        let mut runs = line.runs.clone();
        let first = self.found.found.partition_point(|one| one.row < row);
        for (index, found) in self.found.found.iter().enumerate().skip(first).take_while(|(_, one)| one.row == row) {
            if column_of(shown, found) == column {
                line.found(&found.range, self.here == Some(index), &mut runs);
            }
        }
        runs
    }

    // --- Words ---------------------------------------------------------------------------------------------------------------------------------

    /// What a screen reader says of a row: "line 14, added, included: let sail = 3;".
    pub(crate) fn spoken(&self, row: usize) -> String {
        let Some(shown) = self.row(row) else { return String::new() };
        let line = |column: usize| {
            let line = shown.line(column)?;
            let (kind, number) = match line.cell.kind {
                LineKind::Context => (None, line.cell.numbers.new.or(line.cell.numbers.old)),
                LineKind::Added => (Some("added"), line.cell.numbers.new),
                LineKind::Deleted => (Some("deleted"), line.cell.numbers.old),
            };
            let pick = match self.pick(row, &shown, column) {
                Pick::In => Some("included"),
                Pick::Out => Some("not included"),
                Pick::None | Pick::Some => None,
            };
            let head: Vec<String> = [Some(format!("line {}", number.unwrap_or(0))), kind.map(str::to_owned), pick.map(str::to_owned)]
                .into_iter()
                .flatten()
                .collect();
            let text = if line.text.trim().is_empty() { "empty" } else { line.text.trim() };
            Some(format!("{}: {text}", head.join(", ")))
        };
        match &*shown {
            RowShown::Head { hidden, heading, .. } => {
                let parts: Vec<_> = [hidden_words(*hidden), heading.clone()].into_iter().filter(|part| !part.is_empty()).collect();
                // A row without a word would be silence.
                if parts.is_empty() { "a part of the file".to_owned() } else { parts.join(", ") }
            }
            RowShown::One(_) => line(0).unwrap_or_default(),
            // The same on both sides is said once.
            RowShown::Two(Some(left), Some(right)) if left.cell.kind == LineKind::Context && right.cell.kind == LineKind::Context => {
                line(1).unwrap_or_default()
            }
            RowShown::Two(..) => [line(0), line(1)].into_iter().flatten().collect::<Vec<_>>().join("; "),
        }
    }
}

impl Drag {
    fn covers(&self, row: usize, column: usize) -> bool {
        self.column == column && (self.from.min(self.to)..=self.from.max(self.to)).contains(&row)
    }
}

/// "12 lines hidden"; empty if nothing is, or nobody knows.
pub(crate) fn hidden_words(hidden: Option<u32>) -> String {
    match hidden {
        None | Some(0) => String::new(),
        Some(1) => "1 line hidden".to_owned(),
        Some(lines) => format!("{lines} lines hidden"),
    }
}

/// The numbers of a line in a column as they are written beside it.
pub(crate) fn numbers(shown: &RowShown, column: usize) -> (i32, i32) {
    let LineNumbers { old, new } = shown.line(column).map_or(LineNumbers { old: None, new: None }, |line| line.cell.numbers);
    let number = |number: Option<u32>| number.map_or(0, |number| i32::try_from(number).unwrap_or(i32::MAX));
    (number(old), number(new))
}

/// The first number below `count` for which it is not so any more. It is so for all before it.
fn first_not(count: usize, is_so: impl Fn(usize) -> bool) -> usize {
    let (mut from, mut to) = (0, count);
    while from < to {
        let middle = from + (to - from) / 2;
        if is_so(middle) { from = middle + 1 } else { to = middle }
    }
    from
}

fn hunk_of(shown: &RowShown) -> Option<usize> {
    (0..2).find_map(|column| shown.line(column)?.cell.place).map(|(hunk, _)| hunk)
}

fn column_of(shown: &RowShown, found: &Match) -> usize {
    match shown {
        RowShown::Two(left, _) => match found.place {
            // What is the same on both sides is found once, and shown in the new file.
            DiffPlace::File(_) => 1,
            DiffPlace::Hunk { .. } => {
                let is_deleted = left.as_ref().is_some_and(|line| line.cell.kind == LineKind::Deleted);
                usize::from(!(found.side == DiffSide::Old && is_deleted))
            }
        },
        _ => 0,
    }
}

/// The selected units of the line in a row.
fn part(selected: &Selected, row: usize, line: &Line) -> Option<Range<usize>> {
    let (from, to) = selected.ends();
    if row < from.0 || row > to.0 {
        return None;
    }
    let begin = if row == from.0 { from.1.min(line.length) } else { 0 };
    let end = if row == to.0 { to.1.min(line.length) } else { line.length };
    (begin < end).then_some(begin..end)
}

/// What is to be copied.
pub(crate) struct Copying<S> {
    source: Arc<S>,
    selected: Selected,
}

impl<S: Source> Copying<S> {
    /// The text as it is in the files, without numbers and signs. None if a line of it is too long to be taken whole: a part would be taken for all.
    /// A diff can be large: this belongs on a thread for such work.
    pub(crate) fn text(&self) -> Option<String> {
        let (from, to) = self.selected.ends();
        let end = (to.0 + 1).min(self.source.count());
        let mut out = String::new();
        let mut is_first = true;
        let mut row = from.0;
        while row < end {
            let window = self.source.window(row, PIECE.min(end - row));
            if window.is_empty() {
                break;
            }
            for shown in window.into_iter().map(RowShown::from) {
                if let Some(line) = shown.line(self.selected.column) {
                    if !std::mem::take(&mut is_first) {
                        out.push('\n');
                    }
                    out.push_str(&self.line(row, line)?);
                }
                row += 1;
            }
        }
        Some(out)
    }

    fn line(&self, row: usize, line: &Line) -> Option<String> {
        let Some(part) = part(&self.selected, row, line) else { return Some(String::new()) };
        let is_whole = part.start == 0 && part.end == line.length;
        // Of a long line not all is shown, but whoever takes all of it wants all of it.
        if is_whole && line.cell.cut > 0 {
            return self.source.text_of(line.cell.place, line.cell.numbers);
        }
        Some(line.original(part))
    }
}
