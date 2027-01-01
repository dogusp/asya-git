//! A row as QML draws it: texts with places counted as Qt counts them, in units of UTF-16.

use std::ops::Range;

use asya_for_git_core::{Class, DiffCell, DiffRow, HiddenMark, MarkKind};
use asya_for_git_model::LineKind;

/// What a part of a line is drawn with: its place in the palette of `CodeLine` (`shims/code_line.cpp`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub(crate) enum Ink {
    Keyword = 0,
    String = 1,
    Number = 2,
    Type = 3,
    /// Comments, and what we say at the end of a line.
    Comment = 4,
    /// What can't be seen and was written out.
    Hidden = 5,
    /// The ground of a changed word.
    Word = 8,
    /// The ground of what was found.
    Found = 9,
    /// Of the one of them that the search stands at.
    FoundHere = 10,
}

/// One line of a file, drawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Line {
    pub(crate) cell: DiffCell,
    /// The text, and after it what we say of its end.
    pub(crate) text: String,
    /// So many units of it are of the file.
    pub(crate) length: usize,
    /// Begin, length and [`Ink`] of each part.
    pub(crate) runs: Vec<i32>,
}

/// A row.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::large_enum_variant, reason = "only the rows on the screen are made, and most of them are the large kind")]
pub(crate) enum RowShown {
    Head {
        hunk: Option<usize>,
        gap: usize,
        hidden: Option<u32>,
        heading: String,
    },
    /// A line in one column.
    One(Line),
    Two(Option<Line>, Option<Line>),
}

impl RowShown {
    /// The line in a column: 0 is the left one, or the only one.
    pub(crate) fn line(&self, column: usize) -> Option<&Line> {
        match (self, column) {
            (Self::One(line), 0) => Some(line),
            (Self::Two(left, _), 0) => left.as_ref(),
            (Self::Two(_, right), 1) => right.as_ref(),
            _ => None,
        }
    }
}

impl From<DiffRow> for RowShown {
    fn from(row: DiffRow) -> Self {
        match row {
            DiffRow::Head { hunk, gap, hidden, heading } => Self::Head { hunk, gap, hidden, heading },
            DiffRow::Line(cell) => Self::One(cell.into()),
            DiffRow::Pair(left, right) => Self::Two(left.map(Line::from), right.map(Line::from)),
        }
    }
}

impl From<DiffCell> for Line {
    fn from(cell: DiffCell) -> Self {
        let units = Units::of(&cell.text);
        let mut runs = Vec::new();
        for range in &cell.words {
            units.run(range, Ink::Word, &mut runs);
        }
        for (range, class) in &cell.colours {
            let ink = match class {
                Class::Keyword => Ink::Keyword,
                Class::String => Ink::String,
                Class::Number => Ink::Number,
                Class::Type => Ink::Type,
                Class::Comment => Ink::Comment,
            };
            units.run(range, ink, &mut runs);
        }
        for mark in cell.marks.iter().filter(|mark| mark.kind != MarkKind::Tab) {
            units.run(&mark.range, Ink::Hidden, &mut runs);
        }
        let length = units.at(cell.text.len());
        let mut text = cell.text.clone();
        let end = if cell.cut > 0 {
            format!("  … {} more", super::about::size(u64::try_from(cell.cut).unwrap_or(u64::MAX)))
        } else if cell.has_no_end && cell.kind != LineKind::Context {
            "  (no line break at the end of the file)".to_owned()
        } else {
            String::new()
        };
        if !end.is_empty() {
            runs.extend([number(length), number(end.encode_utf16().count()), Ink::Comment as i32]);
            text.push_str(&end);
        }
        Self { cell, text, length, runs }
    }
}

impl Line {
    /// The runs of places in the decoded text, as a search finds them.
    pub(crate) fn found(&self, range: &Range<usize>, is_here: bool, runs: &mut Vec<i32>) {
        let units = Units::of(&self.cell.text);
        let shown = shown(&self.cell.marks, &self.cell.text, range);
        units.run(&shown, if is_here { Ink::FoundHere } else { Ink::Found }, runs);
    }

    /// The text between two places as it is in the file: what was written out to be seen is itself again.
    pub(crate) fn original(&self, units: Range<usize>) -> String {
        let text = &self.cell.text;
        let places = Units::of(text);
        let (from, to) = (places.byte(units.start), places.byte(units.end));
        let mut out = String::new();
        let mut at = from;
        for mark in self.cell.marks.iter().filter(|mark| mark.range.start < to && mark.range.end > from) {
            out.push_str(text.get(at..mark.range.start).unwrap_or_default());
            out.extend(written(mark, text));
            at = mark.range.end;
        }
        out.push_str(text.get(at..to).unwrap_or_default());
        out
    }
}

/// The character that a mark stands for. None for the end of a line, which is not in its text.
fn written(mark: &HiddenMark, text: &str) -> Option<char> {
    match mark.kind {
        MarkKind::Tab => Some('\t'),
        MarkKind::Return => None,
        _ => {
            let digits = text.get(mark.range.clone())?.strip_prefix("\\u{")?.strip_suffix('}')?;
            char::from_u32(u32::from_str_radix(digits, 16).ok()?)
        }
    }
}

/// Where a part of the decoded text is in the shown one. What was cut off is at its end.
fn shown(marks: &[HiddenMark], text: &str, range: &Range<usize>) -> Range<usize> {
    let place = |wanted: usize, is_end: bool| {
        // How far both texts are, behind the last mark that is passed.
        let (mut in_shown, mut in_decoded) = (0, 0);
        for mark in marks {
            let begin = in_decoded + (mark.range.start - in_shown);
            let end = begin + written(mark, text).map_or(0, char::len_utf8);
            if wanted < end || (wanted == begin && end == begin) {
                return if wanted <= begin {
                    in_shown + (wanted - in_decoded)
                } else if is_end {
                    mark.range.end
                } else {
                    mark.range.start
                };
            }
            (in_shown, in_decoded) = (mark.range.end, end);
        }
        (in_shown + (wanted - in_decoded)).min(text.len())
    };
    place(range.start, false)..place(range.end, true)
}

/// Places of a text in bytes and in units of UTF-16.
struct Units {
    /// The unit that begins at each byte, and the length at the end. None where both are the same.
    places: Option<Vec<usize>>,
    length: usize,
}

impl Units {
    fn of(text: &str) -> Self {
        if text.is_ascii() {
            return Self { places: None, length: text.len() };
        }
        let mut places = Vec::with_capacity(text.len() + 1);
        let mut unit = 0;
        for c in text.chars() {
            places.extend(std::iter::repeat_n(unit, c.len_utf8()));
            unit += c.len_utf16();
        }
        places.push(unit);
        Self { places: Some(places), length: text.len() }
    }

    fn at(&self, byte: usize) -> usize {
        let byte = byte.min(self.length);
        self.places.as_ref().map_or(byte, |places| places[byte])
    }

    /// The byte a unit begins at; the second half of a pair is the whole character.
    fn byte(&self, unit: usize) -> usize {
        match &self.places {
            None => unit.min(self.length),
            Some(places) => {
                let after = places.partition_point(|&place| place <= unit);
                if after == places.len() {
                    return self.length;
                }
                let begin = places[after - 1];
                places.partition_point(|&place| place < begin)
            }
        }
    }

    fn run(&self, range: &Range<usize>, ink: Ink, runs: &mut Vec<i32>) {
        let (from, to) = (self.at(range.start), self.at(range.end));
        if to > from {
            runs.extend([number(from), number(to - from), ink as i32]);
        }
    }
}

pub(super) fn number(number: usize) -> i32 {
    i32::try_from(number).unwrap_or(i32::MAX)
}

#[cfg(test)]
pub(super) mod tests {
    use asya_for_git_model::LineNumbers;

    use super::*;

    pub(in crate::diff) fn cell(kind: LineKind, number: u32, text: &str) -> DiffCell {
        let numbers = LineNumbers { old: (kind != LineKind::Added).then_some(number), new: (kind != LineKind::Deleted).then_some(number) };
        DiffCell {
            kind,
            numbers,
            text: text.to_owned(),
            colours: Vec::new(),
            words: Vec::new(),
            marks: Vec::new(),
            cut: 0,
            has_no_end: false,
            place: None,
        }
    }

    fn mark(range: Range<usize>, kind: MarkKind) -> HiddenMark {
        HiddenMark { range, kind }
    }

    #[test]
    fn places_are_counted_as_qt_does() {
        let units = Units::of("aü\u{1f600}b");
        assert_eq!([0, 1, 3, 7, 8].map(|byte| units.at(byte)), [0, 1, 2, 4, 5]);
        assert_eq!([0, 1, 2, 3, 4, 5, 9].map(|unit| units.byte(unit)), [0, 1, 3, 3, 7, 8, 8]);
        assert_eq!(Units::of("abc").byte(7), 3);
    }

    #[test]
    fn colours_words_and_hidden_characters_are_runs() {
        let mut line = cell(LineKind::Added, 1, "ü let\\u{202e}");
        line.colours = vec![(3..6, Class::Keyword)];
        #[allow(clippy::single_range_in_vec_init, reason = "it is one range")]
        line.words = vec![3..6];
        line.marks = vec![mark(6..14, MarkKind::Direction)];
        let line = Line::from(line);
        assert_eq!(line.runs, [2, 3, Ink::Word as i32, 2, 3, Ink::Keyword as i32, 5, 8, Ink::Hidden as i32]);
        assert_eq!(line.length, 13);
    }

    #[test]
    fn the_end_says_what_is_not_there() {
        let mut long = cell(LineKind::Context, 1, "abc");
        long.cut = 2048;
        let line = Line::from(long);
        assert_eq!((line.text.as_str(), line.length), ("abc  … 2.0 KB more", 3));
        let mut last = cell(LineKind::Added, 1, "abc");
        last.has_no_end = true;
        assert_eq!(Line::from(last.clone()).text, "abc  (no line break at the end of the file)");
        last.kind = LineKind::Context;
        assert_eq!(Line::from(last).text, "abc");
    }

    #[test]
    fn what_is_copied_is_what_is_in_the_file() {
        let mut line = cell(LineKind::Added, 1, "    a\\u{200b}b\\r");
        line.marks = vec![mark(0..4, MarkKind::Tab), mark(5..13, MarkKind::Invisible), mark(14..16, MarkKind::Return)];
        let line = Line::from(line);
        assert_eq!(line.original(0..line.length), "\ta\u{200b}b");
        assert_eq!(line.original(2..5), "\ta", "half a tab is the tab");
        assert_eq!(line.original(4..5), "a");
        assert_eq!(line.original(5..5), "");
    }

    #[test]
    fn what_is_found_is_marked_where_it_is_shown() {
        // "\tab\u{200b}c" in the file.
        let text = "    ab\\u{200b}c";
        let marks = [mark(0..4, MarkKind::Tab), mark(6..14, MarkKind::Invisible)];
        assert_eq!(shown(&marks, text, &(1..3)), 4..6);
        assert_eq!(shown(&marks, text, &(0..1)), 0..4);
        assert_eq!(shown(&marks, text, &(2..7)), 5..15);
        assert_eq!(shown(&marks, text, &(6..7)), 14..15);
        assert_eq!(shown(&marks, text, &(6..90)), 14..15, "what was cut off");
    }
}
