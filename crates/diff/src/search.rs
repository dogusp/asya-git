//! Finding text in a diff.

use std::ops::Range;

use asya_for_git_model::Hunk;

use crate::{Encodings, Place, Row, Rows, Side, WholeFile};

/// A place where the text was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Match {
    /// The row.
    pub row: usize,
    /// The line in it.
    pub place: Place,
    /// The side of the row, if they are side by side. A line that is the same in both files counts once, on the new side.
    pub side: Side,
    /// Where in the decoded text of the line. [`ShownLine::span`](crate::ShownLine::span) makes it a place in the shown one.
    pub range: Range<usize>,
}

/// What was found.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Matches {
    /// From top to bottom; in a row the old side first.
    pub found: Vec<Match>,
    /// There are more than were asked for.
    pub more: bool,
}

/// Finds a text in the rows that are there now, whether its letters are large or small. What is hidden between the hunks is not looked at.
///
/// `file` is the whole new file, once something was expanded.
#[must_use]
pub fn search(rows: &Rows, hunks: &[Hunk], file: Option<&WholeFile>, encodings: Encodings, text: &str, max: usize) -> Matches {
    let wanted: Vec<char> = text.chars().flat_map(char::to_lowercase).collect();
    let mut matches = Matches::default();
    if wanted.is_empty() {
        return matches;
    }
    for (row, content) in rows.window(0, rows.count()).enumerate() {
        let places = match content {
            Row::Head { .. } => [None, None],
            Row::Line(place) => [None, Some(place)],
            Row::Pair { left, right } if left == right => [None, right],
            Row::Pair { left, right } => [left, right],
        };
        for (place, side) in places.into_iter().zip([Side::Old, Side::New]) {
            let Some(place) = place else { continue };
            let between;
            let line = match place {
                Place::Hunk { hunk, line } => hunks.get(hunk).and_then(|hunk| hunk.lines.get(line)),
                Place::File(numbers) => {
                    between = file.and_then(|file| file.line(numbers));
                    between.as_ref()
                }
            };
            let Some(line) = line else { continue };
            let side = if line.numbers.new.is_none() { Side::Old } else { side };
            for range in ranges(&encodings.decode(line), &wanted) {
                if matches.found.len() == max {
                    matches.more = true;
                    return matches;
                }
                matches.found.push(Match { row, place, side, range });
            }
        }
    }
    matches
}

/// Where the wanted small letters are, one after the other without overlap.
fn ranges<'a>(line: &'a str, wanted: &'a [char]) -> impl Iterator<Item = Range<usize>> + 'a {
    let mut at = 0;
    std::iter::from_fn(move || {
        while let Some(first) = line[at..].chars().next() {
            let start = at;
            if let Some(length) = length_of_match(&line[start..], wanted) {
                at += length;
                return Some(start..at);
            }
            at += first.len_utf8();
        }
        None
    })
}

/// How many bytes at the start of the line are the wanted text. One letter can become several small ones.
fn length_of_match(line: &str, wanted: &[char]) -> Option<usize> {
    let mut left = wanted;
    for (at, c) in line.char_indices() {
        for small in c.to_lowercase() {
            match left.split_first() {
                Some((first, rest)) if *first == small => left = rest,
                Some(_) => return None,
                None => break,
            }
        }
        if left.is_empty() {
            return Some(at + c.len_utf8());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use asya_for_git_model::{ChangeKind, DiffContent, DiffLine, EndOfLine, FileDiff, LineKind, LineNumbers, RepoPath};
    use proptest::prelude::*;

    use super::*;
    use crate::{Expand, View};

    fn line(kind: LineKind, old: Option<u32>, new: Option<u32>, text: &str) -> DiffLine {
        DiffLine { kind, numbers: LineNumbers { old, new }, bytes: text.into(), end: EndOfLine::Lf }
    }

    fn file() -> FileDiff {
        let lines = vec![
            line(LineKind::Context, Some(2), Some(2), "Name name"),
            line(LineKind::Deleted, Some(3), None, "old NAME"),
            line(LineKind::Added, None, Some(3), "new name"),
        ];
        FileDiff {
            path: RepoPath::new("n").unwrap(),
            from: None,
            kind: ChangeKind::Modified,
            modes: (None, None),
            content: DiffContent::Text {
                hunks: vec![Hunk { old: (2, 2), new: (2, 2), heading: b"name".to_vec(), lines }],
                long_lines: false,
            },
        }
    }

    fn found(rows: &Rows, file: &FileDiff, whole: Option<&WholeFile>, max: usize) -> (Vec<(usize, Side, Range<usize>)>, bool) {
        let DiffContent::Text { hunks, .. } = &file.content else { unreachable!() };
        let matches = search(rows, hunks, whole, Encodings::default(), "nAme", max);
        (matches.found.into_iter().map(|found| (found.row, found.side, found.range)).collect(), matches.more)
    }

    #[test]
    fn matches_have_their_rows() {
        let file = file();
        let whole = WholeFile::new(b"my name\nName name\nnew name\n".to_vec());
        let mut rows = Rows::new(&file, View::Unified, Some(3));
        let hunk = [(1, Side::New, 0..4), (1, Side::New, 5..9), (2, Side::Old, 4..8), (3, Side::New, 4..8)];
        assert_eq!(found(&rows, &file, Some(&whole), 10), (hunk.to_vec(), false));
        assert_eq!(found(&rows, &file, None, 2), (hunk[..2].to_vec(), true));
        assert_eq!(found(&rows, &file, None, 4), (hunk.to_vec(), false));
        rows.set_view(View::SideBySide);
        assert_eq!(found(&rows, &file, None, 10).0[2..], [(2, Side::Old, 4..8), (2, Side::New, 4..8)]);
        rows.expand(0, Expand::All);
        assert_eq!(found(&rows, &file, Some(&whole), 1), (vec![(0, Side::New, 3..7)], true));
    }

    #[test]
    #[allow(clippy::single_range_in_vec_init, reason = "it is one range")]
    fn letters_of_other_scripts() {
        let all = |line: &str, text: &str| ranges(line, &text.chars().flat_map(char::to_lowercase).collect::<Vec<_>>()).collect::<Vec<_>>();
        assert_eq!(all("SÜß süß", "süß"), [0..5, 6..11]);
        assert_eq!(all("ΑΒΓ", "βγ"), [2..6]);
        // This one becomes two small letters, and the first of them is enough.
        assert_eq!(all("İx", "i"), [0..2]);
        assert_eq!(all("aaaa", "aa"), [0..2, 2..4]);
        assert!(all("", "a").is_empty());
    }

    #[test]
    fn nothing_is_found_for_nothing() {
        let file = file();
        let DiffContent::Text { hunks, .. } = &file.content else { unreachable!() };
        let rows = Rows::new(&file, View::Unified, None);
        assert_eq!(search(&rows, hunks, None, Encodings::default(), "", 10), Matches::default());
    }

    proptest! {
        #[test]
        fn what_is_found_is_the_text(line in "[aAbBüÜ語İ]{0,20}", text in "[abü語]{1,3}") {
            let wanted: Vec<char> = text.chars().flat_map(char::to_lowercase).collect();
            let mut end = 0;
            for range in ranges(&line, &wanted) {
                prop_assert!(range.start >= end);
                prop_assert!(line[range.clone()].to_lowercase().starts_with(&text));
                end = range.end;
            }
        }
    }
}
