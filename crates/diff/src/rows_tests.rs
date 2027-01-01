use asya_for_git_model::{NotShown, RepoPath};
use proptest::prelude::*;

use super::*;

/// A hunk by the signs of its lines.
fn hunk(old: u32, new: u32, signs: &str) -> Hunk {
    let (mut old_count, mut new_count) = (0, 0);
    let mut lines = Vec::new();
    for sign in signs.chars() {
        let kind = match sign {
            '-' => LineKind::Deleted,
            '+' => LineKind::Added,
            _ => LineKind::Context,
        };
        let mut numbers = LineNumbers { old: None, new: None };
        if kind != LineKind::Added {
            numbers.old = Some(old + old_count);
            old_count += 1;
        }
        if kind != LineKind::Deleted {
            numbers.new = Some(new + new_count);
            new_count += 1;
        }
        lines.push(DiffLine { kind, numbers, bytes: Vec::new(), end: EndOfLine::Lf });
    }
    Hunk { old: (old, old_count), new: (new, new_count), heading: Vec::new(), lines }
}

fn file(kind: ChangeKind, hunks: Vec<Hunk>) -> FileDiff {
    let content = DiffContent::Text { hunks, long_lines: false };
    FileDiff { path: RepoPath::new("n").unwrap(), from: None, kind, modes: (None, None), content }
}

fn two_hunks() -> FileDiff {
    file(ChangeKind::Modified, vec![hunk(1, 1, "-++ "), hunk(10, 11, " --+ ")])
}

/// The rows in short: `h0(3)` a head, `f3:4` a line between hunks, `0.1` a line of a hunk, `|` between the sides.
fn show(rows: &Rows) -> Vec<String> {
    let place = |place: Place| match place {
        Place::Hunk { hunk, line } => format!("{hunk}.{line}"),
        Place::File(numbers) => format!("f{}:{}", numbers.old.unwrap(), numbers.new.unwrap()),
    };
    rows.window(0, usize::MAX)
        .map(|row| match row {
            Row::Head { hunk, gap, hidden } => {
                format!("{}{gap}({})", if hunk.is_some() { "h" } else { "end" }, hidden.map_or("?".to_owned(), |hidden| hidden.to_string()))
            }
            Row::Line(line) => place(line),
            Row::Pair { left, right } => format!("{}|{}", left.map(place).unwrap_or_default(), right.map(place).unwrap_or_default()),
        })
        .collect()
}

#[test]
fn unified() {
    let rows = Rows::new(&two_hunks(), View::Unified, Some(20));
    assert_eq!(show(&rows), ["h0(0)", "0.0", "0.1", "0.2", "0.3", "h1(7)", "1.0", "1.1", "1.2", "1.3", "1.4", "end2(7)"]);
}

#[test]
fn side_by_side() {
    let rows = Rows::new(&two_hunks(), View::SideBySide, None);
    assert_eq!(show(&rows), ["h0(0)", "0.0|0.1", "|0.2", "0.3|0.3", "h1(7)", "1.0|1.0", "1.1|1.3", "1.2|", "1.4|1.4", "end2(?)"]);
}

#[test]
fn a_gap_is_expanded() {
    let mut rows = Rows::new(&two_hunks(), View::Unified, None);
    assert!(rows.expand(1, Expand::Down(2)));
    assert!(rows.expand(1, Expand::Up(1)));
    assert_eq!(show(&rows)[5..11], ["f3:4", "f4:5", "h1(4)", "f9:10", "1.0", "1.1"]);
    rows.set_view(View::SideBySide);
    assert_eq!(show(&rows)[4..6], ["f3:4|f3:4", "f4:5|f4:5"]);
    // When all is shown the text goes on without a head.
    assert!(rows.expand(1, Expand::All));
    assert!(!rows.expand(1, Expand::All));
    assert!(!show(&rows).iter().any(|row| row.starts_with("h1")));
    rows.collapse();
    assert!(show(&rows).contains(&"h1(7)".to_owned()));
}

#[test]
fn the_end_waits_for_the_length_of_the_file() {
    let mut rows = Rows::new(&two_hunks(), View::Unified, None);
    assert!(!rows.expand(2, Expand::Down(5)));
    rows.set_new_lines(16);
    assert_eq!(show(&rows).last().unwrap(), "end2(3)");
    assert!(rows.expand(2, Expand::Down(5)));
    assert_eq!(show(&rows)[11..], ["f14:14", "f15:15", "f16:16"]);
    // A file that became shorter meanwhile hides nothing.
    let mut rows = Rows::new(&two_hunks(), View::Unified, Some(2));
    assert_eq!(show(&rows).last().unwrap(), "1.4");
    assert!(!rows.expand(9, Expand::All));
}

#[test]
fn new_deleted_and_unshown_files_have_no_gaps() {
    let new = Rows::new(&file(ChangeKind::Added, vec![hunk(0, 1, "++")]), View::Unified, Some(2));
    assert_eq!(show(&new), ["h0(0)", "0.0", "0.1"]);
    let gone = Rows::new(&file(ChangeKind::Deleted, vec![hunk(1, 0, "--")]), View::SideBySide, None);
    assert_eq!(show(&gone), ["h0(0)", "0.0|", "0.1|"]);
    let mut large = two_hunks();
    large.content = DiffContent::NotShown(NotShown::Large(1));
    assert_eq!(Rows::new(&large, View::Unified, Some(3)).count(), 0);
    assert_eq!(Rows::new(&large, View::Unified, Some(3)).row(0), None);
}

#[test]
fn hunks_that_make_no_sense_do_no_harm() {
    let mut broken = hunk(u32::MAX, 1, " ");
    broken.new = (5, u32::MAX);
    let mut rows = Rows::new(&file(ChangeKind::Modified, vec![broken.clone(), hunk(1, 1, "-"), broken]), View::SideBySide, Some(u32::MAX));
    rows.expand_all();
    assert!(rows.window(0, 100).count() > 0);
}

#[test]
fn the_whole_file_has_its_lines() {
    let numbers = |new| LineNumbers { old: Some(9), new: Some(new) };
    let whole = WholeFile::new(b"a\r\n\nc".to_vec());
    assert_eq!(whole.count(), 3);
    let lines: Vec<_> = (0..5).map(|number| whole.line(numbers(number)).map(|line| (line.bytes, line.end))).collect();
    assert_eq!(
        lines,
        [None, Some((b"a".to_vec(), EndOfLine::CrLf)), Some((Vec::new(), EndOfLine::Lf)), Some((b"c".to_vec(), EndOfLine::None)), None]
    );
    assert_eq!(WholeFile::new(Vec::new()).count(), 0);
    assert_eq!(WholeFile::new(b"a\n".to_vec()).count(), 1);
}

fn any_file() -> impl Strategy<Value = FileDiff> {
    let sign = proptest::sample::select(vec![' ', '+', '-']);
    let hunk_and_gap = (1_u32..30, proptest::collection::vec(sign, 1..12));
    proptest::collection::vec(hunk_and_gap, 1..6).prop_map(|parts| {
        let (mut old, mut new) = (1, 1);
        let hunks = parts.into_iter().map(|(gap, signs)| {
            old += gap;
            new += gap;
            let mut made = hunk(old, new, &signs.into_iter().collect::<String>());
            old += made.old.1;
            new += made.new.1;
            made.old.0 -= u32::from(made.old.1 == 0);
            made.new.0 -= u32::from(made.new.1 == 0);
            made
        });
        file(ChangeKind::Modified, hunks.collect())
    })
}

proptest! {
    #[test]
    fn a_window_is_a_part_of_the_whole(diff in any_file(), split in any::<bool>(), from in 0_usize..80, count in 0_usize..30, gap in 0_usize..6) {
        let mut rows = Rows::new(&diff, if split { View::SideBySide } else { View::Unified }, Some(400));
        rows.expand(gap, Expand::Down(3));
        rows.expand(gap, Expand::Up(2));
        let all: Vec<Row> = rows.window(0, usize::MAX).collect();
        prop_assert_eq!(all.len(), rows.count());
        let expected: Vec<Row> = all.iter().copied().skip(from).take(count).collect();
        prop_assert_eq!(rows.window(from, count).collect::<Vec<_>>(), expected);
    }

    #[test]
    fn every_line_is_there_once_and_in_order(diff in any_file(), split in any::<bool>()) {
        let mut rows = Rows::new(&diff, if split { View::SideBySide } else { View::Unified }, Some(400));
        rows.expand_all();
        let DiffContent::Text { hunks, .. } = &diff.content else { unreachable!() };
        let numbers = |place: Place| match place {
            Place::Hunk { hunk, line } => hunks[hunk].lines[line].numbers,
            Place::File(numbers) => numbers,
        };
        let (mut old, mut new) = (Vec::new(), Vec::new());
        for row in rows.window(0, usize::MAX) {
            match row {
                Row::Head { .. } => return Err(TestCaseError::fail("nothing is hidden any more")),
                Row::Line(place) => {
                    old.extend(numbers(place).old);
                    new.extend(numbers(place).new);
                }
                Row::Pair { left, right } => {
                    old.extend(left.and_then(|place| numbers(place).old));
                    new.extend(right.and_then(|place| numbers(place).new));
                }
            }
        }
        prop_assert_eq!(new, (1..=400).collect::<Vec<u32>>());
        let count = u32::try_from(old.len()).unwrap();
        prop_assert_eq!(old, (1..=count).collect::<Vec<u32>>());
    }

    #[test]
    fn a_line_finds_its_row(diff in any_file(), split in any::<bool>()) {
        let mut rows = Rows::new(&diff, if split { View::SideBySide } else { View::Unified }, None);
        rows.expand(1, Expand::Up(2));
        let DiffContent::Text { hunks, .. } = &diff.content else { unreachable!() };
        for (hunk, content) in hunks.iter().enumerate() {
            for line in 0..content.lines.len() {
                let place = Place::Hunk { hunk, line };
                let found = rows.row(rows.row_of(hunk, line).unwrap()).unwrap();
                let is_it = match found {
                    Row::Line(at) => at == place,
                    Row::Pair { left, right } => left == Some(place) || right == Some(place),
                    Row::Head { .. } => false,
                };
                prop_assert!(is_it);
            }
            prop_assert_eq!(rows.row_of(hunk, content.lines.len()), None);
        }
    }
}
