use std::sync::Arc;

use asya_for_git_core::{DiffCell, DiffPlace, DiffRow, DiffSide, Expand, Match, Matches};
use asya_for_git_model::{LineKind, LineNumbers};

use super::{
    drawn::{Ink, tests::cell},
    find_in,
    sheet::{Change, Pick, Sheet, Source},
};

/// Rows as they stand here. A gap of ten lines is over the second hunk.
#[derive(Clone)]
struct Rows {
    rows: Vec<DiffRow>,
    hidden: u32,
}

fn line(kind: LineKind, number: u32, text: &str, place: Option<(usize, usize)>) -> DiffCell {
    DiffCell { place, ..cell(kind, number, text) }
}

fn head(hunk: usize, hidden: u32) -> DiffRow {
    DiffRow::Head { hunk: Some(hunk), gap: hunk, hidden: Some(hidden), heading: "fn sail".to_owned() }
}

/// 0 head, 1 same, 2 deleted, 3 added, 4 head, 5 added, 6 same.
fn unified() -> Sheet<Rows> {
    use LineKind::{Added, Context, Deleted};
    let one = |kind, number, text, place| DiffRow::Line(line(kind, number, text, Some(place)));
    Sheet::new(Arc::new(Rows {
        rows: vec![
            head(0, 0),
            one(Context, 1, "same", (0, 0)),
            one(Deleted, 2, "old sail", (0, 1)),
            one(Added, 2, "new sail", (0, 2)),
            head(1, 10),
            one(Added, 13, "more sail", (1, 0)),
            one(Context, 14, "", (1, 1)),
        ],
        hidden: 10,
    }))
}

/// 0 head, 1 same, 2 both changed, 3 only added.
fn side_by_side() -> Sheet<Rows> {
    use LineKind::{Added, Context, Deleted};
    let one = |kind, number, text, place| Some(line(kind, number, text, Some(place)));
    Sheet::new(Arc::new(Rows {
        rows: vec![
            head(0, 0),
            DiffRow::Pair(one(Context, 1, "same", (0, 0)), one(Context, 1, "same", (0, 0))),
            DiffRow::Pair(one(Deleted, 2, "old", (0, 1)), one(Added, 2, "new", (0, 2))),
            DiffRow::Pair(None, one(Added, 3, "more", (0, 3))),
        ],
        hidden: 0,
    }))
}

impl Rows {
    fn cells(&self) -> impl Iterator<Item = (usize, &DiffCell)> {
        self.rows.iter().enumerate().flat_map(|(row, shown)| {
            let cells = match shown {
                DiffRow::Head { .. } => [None, None],
                DiffRow::Line(cell) => [Some(cell), None],
                DiffRow::Pair(left, right) => [left.as_ref(), right.as_ref()],
            };
            cells.into_iter().flatten().map(move |cell| (row, cell))
        })
    }
}

impl Source for Rows {
    fn count(&self) -> usize {
        self.rows.len()
    }

    fn window(&self, from: usize, count: usize) -> Vec<DiffRow> {
        self.rows.iter().skip(from).take(count).cloned().collect()
    }

    fn row_of(&self, hunk: usize, line: usize) -> Option<usize> {
        self.cells().find(|(_, cell)| cell.place == Some((hunk, line))).map(|(row, _)| row)
    }

    fn changed(&self, hunk: usize) -> Vec<(usize, LineKind)> {
        let changed = self.cells().filter(|(_, cell)| cell.kind != LineKind::Context);
        let mut lines: Vec<_> =
            changed.filter_map(|(_, cell)| Some((cell.place?, cell.kind))).filter(|(place, _)| place.0 == hunk).collect();
        lines.sort_by_key(|(place, _)| *place);
        lines.into_iter().map(|(place, kind)| (place.1, kind)).collect()
    }

    /// The line 99 is too long.
    fn text_of(&self, place: Option<(usize, usize)>, numbers: LineNumbers) -> Option<String> {
        let words = if place.is_some() { "all of the long line" } else { "all of it between the hunks" };
        (numbers.new != Some(99)).then(|| words.to_owned())
    }

    /// Only the gap over the second hunk has anything.
    fn expand(&mut self, gap: usize, how: Expand) -> bool {
        let Some(at) = self.rows.iter().position(|row| matches!(row, DiffRow::Head { gap: own, .. } if *own == gap)) else { return false };
        if gap != 1 || self.hidden == 0 {
            return false;
        }
        let more = match how {
            Expand::Up(lines) | Expand::Down(lines) => lines.min(self.hidden),
            Expand::All => self.hidden,
        };
        self.hidden -= more;
        let new: Vec<_> = (0..more).map(|number| DiffRow::Line(line(LineKind::Context, number, "between", None))).collect();
        self.rows.remove(at);
        let mut rows = new;
        if self.hidden > 0 {
            rows.insert(if matches!(how, Expand::Up(_)) { 0 } else { rows.len() }, head(1, self.hidden));
        }
        self.rows.splice(at..at, rows);
        true
    }
}

fn picks(sheet: &Sheet<Rows>, column: usize) -> Vec<Pick> {
    (0..sheet.count()).map(|row| sheet.pick(row, &sheet.row(row).unwrap(), column)).collect()
}

fn copied(sheet: &Sheet<Rows>) -> Option<String> {
    sheet.copying().and_then(|copying| copying.text())
}

#[test]
fn a_gap_opens_where_it_is() {
    for (how, change, count) in [
        (Expand::Down(3), Change::Insert { at: 4, count: 3 }, 10),
        (Expand::Up(3), Change::Insert { at: 5, count: 3 }, 10),
        (Expand::All, Change::InsertBehind { row: 4, count: 9 }, 16),
        (Expand::Up(20), Change::InsertBehind { row: 4, count: 9 }, 16),
    ] {
        let mut sheet = unified();
        assert_eq!(sheet.expand(4, how), Some(change), "{how:?}");
        assert_eq!(sheet.count(), count, "{how:?}");
    }
    let mut sheet = unified();
    assert_eq!((sheet.expand(0, Expand::All), sheet.expand(1, Expand::All), sheet.expand(99, Expand::All)), (None, None, None));
}

#[test]
fn without_a_choice_nothing_can_be_chosen() {
    let mut sheet = unified();
    assert!(picks(&sheet, 0).iter().all(|pick| *pick == Pick::None));
    assert!(!sheet.begin_choice(3, 0) && sheet.toggle_row(3).is_none() && sheet.toggle_hunk(3).is_none());
}

#[test]
fn lines_are_chosen_by_dragging() {
    let mut sheet = unified();
    assert!(sheet.set_chosen(Some(vec![vec![1, 2], vec![0]])));
    assert!(!sheet.set_chosen(Some(vec![vec![1, 2], vec![0]])), "nothing is another");
    assert!(!sheet.begin_choice(1, 0), "what did not change is no choice");
    assert!(sheet.begin_choice(5, 0) && sheet.move_choice(3) && !sheet.move_choice(3));
    assert_eq!(picks(&sheet, 0)[2..6], [Pick::In, Pick::Out, Pick::None, Pick::Out], "it is seen before the button is let go");
    assert_eq!(sheet.end_choice(), Some((vec![(0, vec![2]), (1, vec![0])], false)));
    assert_eq!(sheet.end_choice(), None);
    assert!(sheet.begin_choice(3, 0) && sheet.drop_choice() && !sheet.drop_choice());
    assert_eq!(picks(&sheet, 0)[3], Pick::In);
}

#[test]
fn a_hunk_is_chosen_at_once() {
    let mut sheet = unified();
    sheet.set_chosen(Some(vec![vec![2], vec![]]));
    let bars: Vec<_> = (0..7).map(|row| sheet.bar(&sheet.row(row).unwrap())).collect();
    assert_eq!(bars, [Pick::None, Pick::Some, Pick::Some, Pick::Some, Pick::None, Pick::Out, Pick::Out]);
    assert_eq!(sheet.toggle_hunk(1), Some((vec![(0, vec![1, 2])], true)));
    sheet.set_chosen(Some(vec![vec![1, 2], vec![0]]));
    assert_eq!(sheet.toggle_hunk(5), Some((vec![(1, vec![0])], false)));
    assert_eq!(sheet.toggle_hunk(4), None);
}

#[test]
fn beside_each_other_each_side_has_its_choice() {
    let mut sheet = side_by_side();
    sheet.set_chosen(Some(vec![vec![1]]));
    assert_eq!((picks(&sheet, 0)[2], picks(&sheet, 1)[2]), (Pick::In, Pick::Out));
    assert_eq!(sheet.toggle_row(2), Some((vec![(0, vec![1, 2])], true)));
    assert!(sheet.begin_choice(2, 1) && sheet.move_choice(3));
    assert_eq!(picks(&sheet, 0)[2], Pick::In, "the other side stays");
    assert_eq!(sheet.end_choice(), Some((vec![(0, vec![2, 3])], true)));
}

#[test]
fn selected_text_is_copied_without_signs_and_numbers() {
    let mut sheet = unified();
    assert_eq!(copied(&sheet), None);
    sheet.select(5, 4, 0, false);
    assert!(!sheet.has_selection(), "a click selects nothing");
    sheet.select(2, 4, 0, true);
    assert_eq!(copied(&sheet).unwrap(), "sail\nnew sail\nmore");
    assert_eq!(sheet.selection(3, &sheet.row(3).unwrap(), 0), (0, 8));
    assert_eq!(sheet.selection(1, &sheet.row(1).unwrap(), 0), (0, 0));
    sheet.select_all();
    assert_eq!(copied(&sheet).unwrap(), "same\nold sail\nnew sail\nmore sail\n");
    assert!(sheet.select_nothing() && !sheet.select_nothing());
}

#[test]
fn one_side_alone_is_copied() {
    let mut sheet = side_by_side();
    sheet.select_rows(1, 3, 0);
    assert_eq!(copied(&sheet).unwrap(), "same\nold");
    sheet.select_nothing();
    sheet.select_rows(3, 1, 1);
    assert_eq!(copied(&sheet).unwrap(), "same\nnew\nmore");
    assert_eq!(sheet.selection(2, &sheet.row(2).unwrap(), 0), (0, 0));
}

#[test]
fn a_double_click_takes_a_word() {
    let mut sheet = unified();
    sheet.select_word(3, 5, 0);
    assert_eq!(copied(&sheet).unwrap(), "sail");
    sheet.select_word(3, 3, 0);
    assert_eq!(copied(&sheet).unwrap(), "new");
    sheet.select_nothing();
    sheet.select_word(6, 0, 0);
    assert!(!sheet.has_selection());
}

#[test]
fn a_line_that_was_cut_is_copied_whole() {
    let mut long = line(LineKind::Added, 1, "all of", Some((0, 0)));
    long.cut = 14;
    let mut sheet = Sheet::new(Arc::new(Rows { rows: vec![DiffRow::Line(long)], hidden: 0 }));
    sheet.select_all();
    assert_eq!(copied(&sheet).unwrap(), "all of the long line");
    sheet.select(0, 0, 0, false);
    sheet.select(0, 3, 0, true);
    assert_eq!(copied(&sheet).unwrap(), "all");
}

#[test]
fn a_cut_line_between_the_hunks_is_copied_whole_or_not_at_all() {
    for (number, expected) in [(7, Some("all of it between the hunks".to_owned())), (99, None)] {
        let mut long = line(LineKind::Context, number, "all of", None);
        long.cut = 14;
        let mut sheet = Sheet::new(Arc::new(Rows { rows: vec![DiffRow::Line(long)], hidden: 0 }));
        sheet.select_all();
        assert_eq!(copied(&sheet), expected, "never a part that is taken for all of it");
    }
}

#[test]
fn a_drag_over_many_hunks_takes_what_it_passed() {
    use LineKind::{Added, Context, Deleted};
    // Each hunk: head, same, deleted, added.
    let one = |kind, number, place| DiffRow::Line(line(kind, number, "sail", Some(place)));
    let hunk = |at: usize| [head(at, 0), one(Context, 1, (at, 0)), one(Deleted, 2, (at, 1)), one(Added, 2, (at, 2))];
    let mut sheet = Sheet::new(Arc::new(Rows { rows: (0..5).flat_map(hunk).collect(), hidden: 0 }));
    sheet.set_chosen(Some(vec![Vec::new(); 5]));
    let mut drag = |from, to| {
        assert!(sheet.begin_choice(from, 0));
        sheet.move_choice(to);
        sheet.end_choice().unwrap().0
    };
    assert_eq!(drag(7, 14), [(1, vec![2]), (2, vec![1, 2]), (3, vec![1])]);
    assert_eq!(drag(14, 7), [(1, vec![2]), (2, vec![1, 2]), (3, vec![1])], "upwards too");
    assert_eq!(drag(3, 5), [(0, vec![2])], "a head and what is the same count for nothing");
    assert_eq!(drag(2, 19).len(), 5);
    assert_eq!(drag(10, 10), [(2, vec![1])]);
}

#[test]
fn the_search_goes_around() {
    let mut sheet = unified();
    let at = |row, hunk, line, range| Match { row, place: DiffPlace::Hunk { hunk, line }, side: DiffSide::New, range };
    let found = || Matches { found: vec![at(2, 0, 1, 4..8), at(3, 0, 2, 4..8), at(5, 1, 0, 5..9)], more: false };
    assert_eq!(sheet.set_found(found(), 3), Some(3));
    assert_eq!(sheet.found(), (3, 2, false));
    assert_eq!(sheet.runs(3, &sheet.row(3).unwrap(), 0), [4, 4, Ink::FoundHere as i32]);
    assert_eq!(sheet.runs(2, &sheet.row(2).unwrap(), 0), [4, 4, Ink::Found as i32]);
    assert_eq!([sheet.go_on(true), sheet.go_on(true), sheet.go_on(false)], [Some(5), Some(2), Some(5)]);
    assert_eq!(sheet.set_found(found(), 6), Some(2), "after the last comes the first");
    assert_eq!(sheet.set_found(Matches::default(), 0), None);
    assert_eq!((sheet.go_on(true), sheet.found()), (None, (0, 0, false)));
}

#[test]
fn what_is_found_is_marked_on_its_side() {
    let mut sheet = side_by_side();
    let at = |line, side| Match { row: 2, place: DiffPlace::Hunk { hunk: 0, line }, side, range: 0..1 };
    sheet.set_found(Matches { found: vec![at(1, DiffSide::Old), at(2, DiffSide::New)], more: true }, 0);
    let row = sheet.row(2).unwrap();
    assert_eq!(sheet.runs(2, &row, 0), [0, 1, Ink::FoundHere as i32]);
    assert_eq!(sheet.runs(2, &row, 1), [0, 1, Ink::Found as i32]);
}

#[test]
fn rows_are_read_out() {
    let mut sheet = unified();
    sheet.set_chosen(Some(vec![vec![2], vec![]]));
    assert_eq!(sheet.spoken(1), "line 1: same");
    assert_eq!(sheet.spoken(2), "line 2, deleted, not included: old sail");
    assert_eq!(sheet.spoken(3), "line 2, added, included: new sail");
    assert_eq!(sheet.spoken(4), "10 lines hidden, fn sail");
    assert_eq!(sheet.spoken(0), "fn sail");
    assert_eq!(sheet.spoken(6), "line 14: empty");
    assert_eq!(sheet.spoken(99), "");
    let bare = DiffRow::Head { hunk: Some(0), gap: 0, hidden: None, heading: String::new() };
    assert_eq!(Sheet::new(Arc::new(Rows { rows: vec![bare], hidden: 0 })).spoken(0), "a part of the file");
    let sheet = side_by_side();
    assert_eq!(sheet.spoken(1), "line 1: same");
    assert_eq!(sheet.spoken(2), "line 2, deleted: old; line 2, added: new");
}

#[test]
fn a_place_is_found_again_in_other_rows() {
    let sheet = unified();
    assert_eq!((sheet.anchor(0), sheet.anchor(4), sheet.anchor(7)), (Some((0, 0)), Some((1, 0)), None));
    assert_eq!(sheet.source().row_of(1, 0), Some(5));
}

#[test]
fn what_is_discarded_is_the_line_or_the_hunk_of_the_row() {
    #[allow(clippy::type_complexity, reason = "it is what the sheet gives")]
    let lines = |choice: Option<(Vec<(usize, Vec<usize>)>, bool)>| crate::changing::by_hunk(2, choice.unwrap().0);
    let mut sheet = unified();
    // Whether they are in the commit counts for nothing.
    for chosen in [vec![vec![1, 2], vec![0]], vec![vec![], vec![]]] {
        sheet.set_chosen(Some(chosen));
        assert_eq!(lines(sheet.toggle_row(2)), [vec![1], vec![]]);
        assert_eq!(lines(sheet.toggle_row(5)), [vec![], vec![0]]);
        assert_eq!(lines(sheet.toggle_hunk(3)), [vec![1, 2], vec![]]);
        assert!(sheet.toggle_row(1).is_none() && sheet.toggle_row(4).is_none());
    }
    let mut sheet = side_by_side();
    sheet.set_chosen(Some(vec![vec![]]));
    assert_eq!(lines(sheet.toggle_row(2)), [vec![1, 2], vec![]], "both sides of a row are its line");
}

#[test]
fn find_needs_a_file_that_is_shown() {
    assert!(find_in(true, true).is_on());
    assert!(!find_in(true, false).is_on() && !find_in(false, true).is_on());
}
