//! From the bytes of a line to what is seen of it.

use std::{borrow::Cow, ops::Range};

use asya_for_git_model::{DiffLine, EndOfLine, Hunk, LineKind, Span, is_hidden};

/// How the bytes of a file become text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Encoding {
    /// UTF-8, with or without a mark at the start.
    #[default]
    Utf8,
    /// UTF-16, the lower byte first; only by its mark at the start.
    Utf16Le,
    /// UTF-16, the higher byte first; only by its mark at the start.
    Utf16Be,
    /// Every byte is a character. The guess when it is no UTF-8, which the interface tells. The bytes 0x80 to 0x9f are those of Windows-1252, as in
    /// browsers.
    Latin1,
}

impl Encoding {
    /// Tells the encoding of a whole file.
    #[must_use]
    pub fn of_file(bytes: &[u8]) -> Self {
        Self::by_mark(bytes).unwrap_or(if std::str::from_utf8(bytes).is_ok() { Self::Utf8 } else { Self::Latin1 })
    }

    fn by_mark(start: &[u8]) -> Option<Self> {
        match start {
            [0xff, 0xfe, ..] => Some(Self::Utf16Le),
            [0xfe, 0xff, ..] => Some(Self::Utf16Be),
            _ => None,
        }
    }

    /// The text of a line, without its end. A byte that doesn't fit becomes U+FFFD.
    ///
    /// Git ends lines at the byte 0x0a, so in UTF-16 the other half of the newline is at the start of the next line or at the end of this one.
    #[must_use]
    pub fn decode(self, line: &[u8]) -> Cow<'_, str> {
        let odd = line.len() % 2 == 1;
        match self {
            Self::Utf8 => String::from_utf8_lossy(line),
            Self::Latin1 => Cow::Owned(line.iter().map(|&byte| windows_1252(byte)).collect()),
            Self::Utf16Le => Cow::Owned(utf16(if odd { &line[1..] } else { line }, u16::from_le_bytes)),
            Self::Utf16Be => Cow::Owned(utf16(if odd { &line[..line.len() - 1] } else { line }, u16::from_be_bytes)),
        }
    }
}

fn utf16(bytes: &[u8], unit: fn([u8; 2]) -> u16) -> String {
    let units = bytes.as_chunks::<2>().0.iter().map(|&pair| unit(pair));
    let mut text: String = char::decode_utf16(units).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)).collect();
    if text.ends_with('\r') {
        text.pop();
    }
    text
}

fn windows_1252(byte: u8) -> char {
    // The five that Windows-1252 leaves free are the control characters of Latin-1.
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•',
        '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
    ];
    match byte {
        0x80..=0x9f => HIGH[usize::from(byte - 0x80)],
        _ => char::from(byte),
    }
}

/// The encodings of both sides. They differ if the change was to convert the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Encodings {
    /// Of the old file.
    pub old: Encoding,
    /// Of the new file.
    pub new: Encoding,
}

impl Encodings {
    /// Tells them by the lines of a diff. Marks of UTF-16 are only seen if the first line is among them; [`Encoding::of_file`] of the whole files is surer.
    #[must_use]
    pub fn of_hunks(hunks: &[Hunk]) -> Self {
        let side = |other: LineKind, number: fn(&DiffLine) -> Option<u32>| {
            let lines = || hunks.iter().flat_map(|hunk| &hunk.lines).filter(move |line| line.kind != other);
            lines().next().filter(|line| number(line) == Some(1)).and_then(|line| Encoding::by_mark(&line.bytes)).unwrap_or_else(|| {
                if lines().all(|line| std::str::from_utf8(&line.bytes).is_ok()) { Encoding::Utf8 } else { Encoding::Latin1 }
            })
        };
        Self { old: side(LineKind::Added, |line| line.numbers.old), new: side(LineKind::Deleted, |line| line.numbers.new) }
    }

    /// The text of a line of a diff: a deleted one has the encoding of the old file, the others that of the new one.
    #[must_use]
    pub fn decode<'a>(&self, line: &'a DiffLine) -> Cow<'a, str> {
        let encoding = if line.kind == LineKind::Deleted { self.old } else { self.new };
        encoding.decode(&line.bytes)
    }
}

/// How text is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextOptions {
    /// A tab goes to the next multiple of this.
    pub tab_width: usize,
    /// So many bytes of a line are shown.
    pub line_max: usize,
}

impl Default for TextOptions {
    fn default() -> Self {
        Self { tab_width: 4, line_max: 5_000 }
    }
}

/// What a mark stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MarkKind {
    /// A tab, shown as spaces.
    Tab,
    /// Turns the direction of the text around it, so that code can look like other code.
    Direction,
    /// Takes no room.
    Invisible,
    /// A control character.
    Control,
    /// The carriage return of a line that ends with one while the interface wants to show ends of lines.
    Return,
}

/// A place in the shown text that stands for something that can't be seen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mark {
    /// Where, in bytes of the shown text.
    pub range: Range<usize>,
    /// What it is.
    pub kind: MarkKind,
}

/// A line as it is shown: tabs as spaces, hidden characters written out as `\u{202e}`, long lines cut.
///
/// It is for looking at only. What is copied comes from the decoded text, what goes back to Git from the bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShownLine {
    /// The text.
    pub text: String,
    /// What was made visible.
    pub marks: Vec<Mark>,
    /// How many bytes of the decoded text are left out at the end.
    pub cut: usize,
    /// How much of the decoded text is in it.
    kept: usize,
    /// For each mark, where it stood in the decoded text.
    places: Vec<Range<usize>>,
}

impl ShownLine {
    /// Makes the shown text of a decoded line.
    #[must_use]
    pub fn new(line: &str, options: &TextOptions) -> Self {
        let kept = line.floor_char_boundary(options.line_max);
        let mut shown = Self { text: String::with_capacity(kept), marks: Vec::new(), cut: line.len() - kept, kept, places: Vec::new() };
        let mut column = 0;
        for (at, c) in line[..kept].char_indices() {
            let Some(kind) = hidden(c) else {
                shown.text.push(c);
                column += 1;
                continue;
            };
            let start = shown.text.len();
            if kind == MarkKind::Tab {
                let width = options.tab_width.clamp(1, 16);
                shown.text.extend(std::iter::repeat_n(' ', width - column % width));
            } else {
                shown.text.extend(c.escape_unicode());
            }
            column += shown.text.len() - start;
            shown.marks.push(Mark { range: start..shown.text.len(), kind });
            shown.places.push(at..at + c.len_utf8());
        }
        shown
    }

    /// Makes the shown text of a line and writes its end out if it is `\r\n`, for a change of nothing but ends of lines.
    #[must_use]
    pub fn with_end(line: &str, end: EndOfLine, options: &TextOptions) -> Self {
        let mut shown = Self::new(line, options);
        if end == EndOfLine::CrLf && shown.cut == 0 {
            let start = shown.text.len();
            shown.text.push_str("\\r");
            shown.marks.push(Mark { range: start..shown.text.len(), kind: MarkKind::Return });
            shown.places.push(line.len()..line.len());
        }
        shown
    }

    /// Where a part of the decoded text is in the shown one. None if it was cut off. A part of a hidden character is all of it.
    #[must_use]
    pub fn span(&self, range: &Range<usize>) -> Option<Span> {
        if range.start >= range.end || range.start >= self.kept {
            return None;
        }
        Some(Span { range: self.place(range.start, false)..self.place(range.end.min(self.kept), true) })
    }

    fn place(&self, at: usize, is_end: bool) -> usize {
        let before = self.places.partition_point(|place| place.end <= at && !place.is_empty());
        if let (Some(place), Some(mark)) = (self.places.get(before), self.marks.get(before))
            && place.start < at
        {
            return if is_end { mark.range.end } else { mark.range.start };
        }
        match before.checked_sub(1) {
            Some(last) => self.marks[last].range.end + (at - self.places[last].end),
            None => at,
        }
    }
}

/// Which characters are hidden is told by the model, for names, messages and diffs alike; here only what kind they are.
fn hidden(c: char) -> Option<MarkKind> {
    match c {
        '\t' => Some(MarkKind::Tab),
        _ if !is_hidden(c) => None,
        _ if c.is_control() => Some(MarkKind::Control),
        '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => Some(MarkKind::Direction),
        _ => Some(MarkKind::Invisible),
    }
}

#[cfg(test)]
mod tests {
    use asya_for_git_model::LineNumbers;
    use proptest::prelude::*;

    use super::*;

    fn show(line: &str) -> ShownLine {
        ShownLine::new(line, &TextOptions::default())
    }

    #[test]
    fn encodings_are_told() {
        assert_eq!(Encoding::of_file(b""), Encoding::Utf8);
        assert_eq!(Encoding::of_file("süß".as_bytes()), Encoding::Utf8);
        assert_eq!(Encoding::of_file(b"s\xfc\xdf"), Encoding::Latin1);
        assert_eq!(Encoding::of_file(b"\xff\xfea\0"), Encoding::Utf16Le);
        assert_eq!(Encoding::of_file(b"\xfe\xff\0a"), Encoding::Utf16Be);
    }

    #[test]
    fn bytes_become_text() {
        assert_eq!(Encoding::Utf8.decode("süß".as_bytes()), "süß");
        assert_eq!(Encoding::Utf8.decode(b"a\xff"), "a\u{fffd}");
        assert_eq!(Encoding::Latin1.decode(b"s\xfc\xdf \x80\x93\x81"), "süß €“\u{81}");
        assert_eq!(windows_1252(0x9f), 'Ÿ');
    }

    #[test]
    fn utf_16_is_read_although_git_split_its_newlines() {
        let text = "\u{feff}añ\r\nb\u{1f600}\nc";
        for (encoding, bytes) in [
            (Encoding::Utf16Le, text.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>()),
            (Encoding::Utf16Be, text.encode_utf16().flat_map(u16::to_be_bytes).collect()),
        ] {
            assert_eq!(Encoding::of_file(&bytes), encoding);
            let lines: Vec<_> = bytes.split(|&byte| byte == b'\n').map(|line| encoding.decode(line)).collect();
            assert_eq!(lines, ["\u{feff}añ", "b\u{1f600}", "c"], "{encoding:?}");
        }
    }

    #[test]
    fn each_side_has_its_encoding() {
        let line = |kind, number, bytes: &[u8]| DiffLine {
            kind,
            numbers: LineNumbers { old: Some(number), new: Some(number) },
            bytes: bytes.to_vec(),
            end: EndOfLine::Lf,
        };
        let hunk = |lines| Hunk { old: (1, 1), new: (1, 1), heading: Vec::new(), lines };
        let converted = [hunk(vec![line(LineKind::Deleted, 1, b"\xfc"), line(LineKind::Added, 1, "ü".as_bytes())])];
        let encodings = Encodings::of_hunks(&converted);
        assert_eq!(encodings, Encodings { old: Encoding::Latin1, new: Encoding::Utf8 });
        assert!(converted[0].lines.iter().all(|line| encodings.decode(line) == "ü"));
        // The two bytes are a mark only at the start of the file.
        for (number, expected) in [(1, Encoding::Utf16Le), (2, Encoding::Latin1)] {
            assert_eq!(Encodings::of_hunks(&[hunk(vec![line(LineKind::Added, number, b"\xff\xfea\0")])]).new, expected);
        }
        assert_eq!(Encodings::of_hunks(&[]), Encodings::default());
    }

    #[test]
    fn tabs_go_to_their_columns() {
        let shown = show("\ta\tüb\t");
        assert_eq!(shown.text, "    a   üb  ");
        assert!(shown.marks.iter().all(|mark| mark.kind == MarkKind::Tab));
        assert_eq!(shown.marks[1].range, 5..8);
        assert_eq!(shown.span(&(1..2)).unwrap().range, 4..5);
        assert_eq!(shown.span(&(0..1)).unwrap().range, 0..4);
        assert_eq!(shown.span(&(3..6)).unwrap().range, 8..11);
    }

    #[test]
    fn hidden_characters_are_written_out() {
        let shown = show("a\u{202e}b\u{200b}\u{1b}");
        assert_eq!(shown.text, "a\\u{202e}b\\u{200b}\\u{1b}");
        let kinds: Vec<_> = shown.marks.iter().map(|mark| (mark.kind, &shown.text[mark.range.clone()])).collect();
        assert_eq!(kinds, [(MarkKind::Direction, "\\u{202e}"), (MarkKind::Invisible, "\\u{200b}"), (MarkKind::Control, "\\u{1b}")]);
        // Half of a character is all of it.
        assert_eq!(shown.span(&(2..3)).unwrap().range, 1..9);
        assert_eq!(shown.span(&(4..5)).unwrap().range, 9..10);
    }

    #[test]
    fn the_model_says_what_is_hidden() {
        assert_eq!(show("\u{e0101}\r").text, "\\u{e0101}\\u{d}");
        assert_eq!(show("\u{e0101}\r").marks.iter().map(|mark| mark.kind).collect::<Vec<_>>(), [MarkKind::Invisible, MarkKind::Control]);
        // An ordinary emoji carries this one.
        assert!(show("\u{2764}\u{fe0f}").marks.is_empty());
    }

    #[test]
    fn long_lines_are_cut_between_characters() {
        let options = TextOptions { line_max: 4, ..TextOptions::default() };
        let shown = ShownLine::new("abcüdef", &options);
        assert_eq!((shown.text.as_str(), shown.cut), ("abc", 5));
        assert_eq!(shown.span(&(1..6)).unwrap().range, 1..3);
        assert_eq!(shown.span(&(3..6)), None);
        assert_eq!(shown.span(&(2..2)), None);
        assert_eq!(ShownLine::with_end("abcdef", EndOfLine::CrLf, &options).text, "abcd");
    }

    #[test]
    fn the_end_of_a_line_can_be_seen() {
        let shown = ShownLine::with_end("a\t", EndOfLine::CrLf, &TextOptions::default());
        assert_eq!(shown.text, "a   \\r");
        assert_eq!(shown.marks[1], Mark { range: 4..6, kind: MarkKind::Return });
        assert_eq!(shown.span(&(0..2)).unwrap().range, 0..4);
        assert_eq!(ShownLine::with_end("a", EndOfLine::Lf, &TextOptions::default()), show("a"));
    }

    proptest! {
        #[test]
        fn places_stay_right(
            pieces in proptest::collection::vec(proptest::sample::select(vec!["a", "ü", "語", "\t", "\u{202e}", "\0", "\u{1f600}", "\u{200b}"]), 0..20),
            line_max in 0_usize..40,
            tab_width in 0_usize..20,
        ) {
            let line = pieces.concat();
            let shown = ShownLine::new(&line, &TextOptions { tab_width, line_max });
            prop_assert_eq!(shown.cut + shown.kept, line.len());
            prop_assert!(shown.text.chars().all(|c| hidden(c).is_none()));
            let mut end = 0;
            for (at, c) in line.char_indices() {
                let span = shown.span(&(at..at + c.len_utf8()));
                prop_assert_eq!(span.is_some(), at < shown.kept);
                if let Some(Span { range }) = span {
                    prop_assert_eq!(range.start, end);
                    if hidden(c).is_none() {
                        let mut bytes = [0; 4];
                        prop_assert_eq!(&shown.text[range.clone()], &*c.encode_utf8(&mut bytes));
                    }
                    end = range.end;
                }
            }
            prop_assert_eq!(end, shown.text.len());
        }

        #[test]
        fn any_bytes_can_be_shown(bytes in proptest::collection::vec(any::<u8>(), 0..60)) {
            for encoding in [Encoding::Utf8, Encoding::Utf16Le, Encoding::Utf16Be, Encoding::Latin1] {
                let _ = show(&encoding.decode(&bytes));
            }
        }
    }
}
