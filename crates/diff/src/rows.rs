//! The flat list of rows the interface shows.
//!
//! [`Rows`] holds where hunks, gaps and changed places start, not the rows: a window of it is worked out when it is asked for, so a diff of a
//! hundred thousand lines costs as much as its hunks.

use std::ops::Range;

use asya_for_git_model::{ChangeKind, DiffContent, DiffLine, EndOfLine, FileDiff, Hunk, LineKind, LineNumbers};

/// One of the two files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    /// The file before.
    Old,
    /// The file after.
    New,
}

/// How a diff is laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum View {
    /// Both files in one column.
    #[default]
    Unified,
    /// The old file left, the new one right.
    SideBySide,
}

/// Where the line of a row is found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Place {
    /// In the diff.
    Hunk {
        /// The place of the hunk.
        hunk: usize,
        /// The place of the line in it.
        line: usize,
    },
    /// Between the hunks, the same in both files: [`WholeFile::line`] has it.
    File(LineNumbers),
}

/// A row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Row {
    /// The head of a hunk, and the place to expand what is hidden above it. Without a hunk it is what is hidden below the last one.
    Head {
        /// The hunk under it.
        hunk: Option<usize>,
        /// The gap to give to [`Rows::expand`]. It has the number of the hunk under it.
        gap: usize,
        /// How many lines are hidden there. None as long as nobody said how many lines the file has.
        hidden: Option<u32>,
    },
    /// A line, in the unified view.
    Line(Place),
    /// A line of each file, side by side. One that is the same in both has the same place twice.
    Pair {
        /// The old file.
        left: Option<Place>,
        /// The new file.
        right: Option<Place>,
    },
}

/// Which lines of a gap are to be shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Expand {
    /// So many more under the hunk above.
    Down(u32),
    /// So many more over the hunk below.
    Up(u32),
    /// All of them.
    All,
}

/// The lines between two hunks.
#[derive(Debug, Clone, Copy)]
struct Gap {
    /// The first line in both files.
    old: u32,
    new: u32,
    /// How many there are, if that is known.
    length: Option<u32>,
    /// How many of them are shown at its start and at its end.
    top: u32,
    bottom: u32,
}

impl Gap {
    fn hidden(&self) -> Option<u32> {
        self.length.map(|length| length - self.top - self.bottom)
    }
}

/// A stretch of a hunk: lines that did not change, or deleted ones followed by added ones.
#[derive(Debug, Clone, Copy)]
struct Stretch {
    hunk: usize,
    first: usize,
    same: usize,
    deleted: usize,
    added: usize,
}

#[derive(Debug, Clone, Copy)]
enum Part {
    Head { hunk: Option<usize>, gap: usize, hidden: Option<u32> },
    File { old: u32, new: u32 },
    Lines { hunk: usize, first: usize, count: usize },
    Changed(Stretch),
}

/// The rows of a diff.
#[derive(Debug, Clone)]
pub struct Rows {
    view: View,
    hunks: usize,
    gaps: Vec<Gap>,
    stretches: Vec<Stretch>,
    /// The parts with the number of their first row, in order. Each has at least one row.
    parts: Vec<(usize, Part)>,
    count: usize,
}

impl Rows {
    /// The rows of a file, with everything between the hunks hidden. A file without text has none.
    ///
    /// `new_lines` is how many lines the new file has ([`WholeFile::count`]), if that is known already; see [`Rows::set_new_lines`].
    #[must_use]
    pub fn new(file: &FileDiff, view: View, new_lines: Option<u32>) -> Self {
        let hunks: &[Hunk] = if let DiffContent::Text { hunks, .. } = &file.content { hunks } else { &[] };
        let mut gaps = Vec::with_capacity(hunks.len() + 1);
        let (mut old, mut new) = (1, 1);
        for hunk in hunks {
            // Of no lines Git writes the number of the line before them.
            let start = |range: (u32, u32)| range.0.saturating_add(u32::from(range.1 == 0));
            let length = start(hunk.new).saturating_sub(new).min(start(hunk.old).saturating_sub(old));
            gaps.push(Gap { old, new, length: Some(length), top: 0, bottom: 0 });
            old = start(hunk.old).saturating_add(hunk.old.1);
            new = start(hunk.new).saturating_add(hunk.new.1);
        }
        let whole = matches!(file.kind, ChangeKind::Added | ChangeKind::Deleted | ChangeKind::TypeChanged) || hunks.is_empty();
        gaps.push(Gap { old, new, length: whole.then_some(0), top: 0, bottom: 0 });
        let stretches = hunks.iter().enumerate().flat_map(|(index, hunk)| stretches(index, &hunk.lines)).collect();
        let mut rows = Self { view, hunks: hunks.len(), gaps, stretches, parts: Vec::new(), count: 0 };
        rows.lay_out();
        if let Some(lines) = new_lines {
            rows.set_new_lines(lines);
        }
        rows
    }

    /// Says how many lines the new file has, so that what is under the last hunk can be expanded.
    pub fn set_new_lines(&mut self, lines: u32) {
        if let Some(last) = self.gaps.last_mut()
            && last.length.is_none()
        {
            last.length = Some(lines.saturating_add(1).saturating_sub(last.new));
            self.lay_out();
        }
    }

    /// Changes between unified and side by side. What was expanded stays so.
    pub fn set_view(&mut self, view: View) {
        self.view = view;
        self.lay_out();
    }

    /// How many rows there are.
    #[must_use]
    pub fn count(&self) -> usize {
        self.count
    }

    /// Shows more lines of a gap. Gives whether anything changed; nothing does while the length of the gap is not known.
    pub fn expand(&mut self, gap: usize, how: Expand) -> bool {
        let Some(gap) = self.gaps.get_mut(gap) else { return false };
        let hidden = gap.hidden().unwrap_or(0);
        let more = match how {
            Expand::Down(lines) | Expand::Up(lines) => lines.min(hidden),
            Expand::All => hidden,
        };
        if more == 0 {
            return false;
        }
        if matches!(how, Expand::Up(_)) {
            gap.bottom += more;
        } else {
            gap.top += more;
        }
        self.lay_out();
        true
    }

    /// Shows the whole file.
    pub fn expand_all(&mut self) {
        for gap in &mut self.gaps {
            gap.top += gap.hidden().unwrap_or(0);
        }
        self.lay_out();
    }

    /// Hides everything between the hunks again.
    pub fn collapse(&mut self) {
        for gap in &mut self.gaps {
            (gap.top, gap.bottom) = (0, 0);
        }
        self.lay_out();
    }

    /// A row.
    #[must_use]
    pub fn row(&self, index: usize) -> Option<Row> {
        self.window(index, 1).next()
    }

    /// The rows from one on, as many as there are up to `count`.
    pub fn window(&self, from: usize, count: usize) -> impl Iterator<Item = Row> + '_ {
        let mut part = self.parts.partition_point(|&(first, _)| first <= from).saturating_sub(1);
        (from..from.saturating_add(count).min(self.count)).map(move |index| {
            if self.parts.get(part + 1).is_some_and(|&(first, _)| first <= index) {
                part += 1;
            }
            let (first, kind) = self.parts[part];
            self.row_of_part(kind, index - first)
        })
    }

    /// The row a line of a hunk is in.
    #[must_use]
    pub fn row_of(&self, hunk: usize, line: usize) -> Option<usize> {
        self.parts.iter().find_map(|&(row, part)| match part {
            Part::Lines { hunk: own, first, count } if own == hunk => {
                line.checked_sub(first).filter(|&inside| inside < count).map(|inside| row + inside)
            }
            Part::Changed(stretch) if stretch.hunk == hunk => {
                let inside = line.checked_sub(stretch.first)?;
                if inside < stretch.deleted {
                    return Some(row + inside);
                }
                Some(inside - stretch.deleted).filter(|&inside| inside < stretch.added).map(|inside| row + inside)
            }
            _ => None,
        })
    }

    fn row_of_part(&self, part: Part, inside: usize) -> Row {
        let place = |place: Place| match self.view {
            View::Unified => Row::Line(place),
            View::SideBySide => Row::Pair { left: Some(place), right: Some(place) },
        };
        match part {
            Part::Head { hunk, gap, hidden } => Row::Head { hunk, gap, hidden },
            Part::File { old, new } => {
                let inside = u32::try_from(inside).unwrap_or(u32::MAX);
                place(Place::File(LineNumbers { old: Some(old.saturating_add(inside)), new: Some(new.saturating_add(inside)) }))
            }
            Part::Lines { hunk, first, .. } => place(Place::Hunk { hunk, line: first + inside }),
            Part::Changed(Stretch { hunk, first, deleted, added, .. }) => Row::Pair {
                left: (inside < deleted).then_some(Place::Hunk { hunk, line: first + inside }),
                right: (inside < added).then_some(Place::Hunk { hunk, line: first + deleted + inside }),
            },
        }
    }

    fn lay_out(&mut self) {
        let mut parts = Vec::new();
        let mut count = 0;
        let mut add = |rows: usize, part: Part| {
            if rows > 0 {
                parts.push((count, part));
                count += rows;
            }
        };
        let mut stretches = self.stretches.iter().peekable();
        for (index, gap) in self.gaps.iter().enumerate() {
            let hunk = (index < self.hunks).then_some(index);
            let hidden = gap.hidden();
            add(gap.top as usize, Part::File { old: gap.old, new: gap.new });
            // A head stands where lines are missing, and over a hunk that had nothing before it. Where all is shown, the text goes on.
            let head = hidden != Some(0) || (hunk.is_some() && gap.length == Some(0));
            add(usize::from(head), Part::Head { hunk, gap: index, hidden });
            let skipped = gap.length.unwrap_or(0) - gap.bottom;
            add(gap.bottom as usize, Part::File { old: gap.old.saturating_add(skipped), new: gap.new.saturating_add(skipped) });
            while let Some(&stretch) = stretches.next_if(|stretch| Some(stretch.hunk) == hunk) {
                let Stretch { hunk, first, same, deleted, added } = stretch;
                if same > 0 || self.view == View::Unified {
                    let count = same + deleted + added;
                    add(count, Part::Lines { hunk, first, count });
                } else {
                    add(deleted.max(added), Part::Changed(stretch));
                }
            }
        }
        self.parts = parts;
        self.count = count;
    }
}

fn stretches(hunk: usize, lines: &[DiffLine]) -> Vec<Stretch> {
    let mut stretches = Vec::new();
    let mut first = 0;
    while first < lines.len() {
        let run = |from: usize, kind: LineKind| lines[from..].iter().take_while(|line| line.kind == kind).count();
        let same = run(first, LineKind::Context);
        let deleted = if same > 0 { 0 } else { run(first, LineKind::Deleted) };
        let added = if same > 0 { 0 } else { run(first + deleted, LineKind::Added) };
        stretches.push(Stretch { hunk, first, same, deleted, added });
        first += same + deleted + added;
    }
    stretches
}

/// The whole new file, for the lines between the hunks.
#[derive(Debug, Clone)]
pub struct WholeFile {
    bytes: Vec<u8>,
    /// Where each line starts, and the end of the file.
    starts: Vec<usize>,
}

impl WholeFile {
    /// Takes the bytes of the new file, as Git has them.
    #[must_use]
    pub fn new(bytes: Vec<u8>) -> Self {
        let mut starts = vec![0];
        starts.extend(bytes.iter().enumerate().filter(|&(_, &byte)| byte == b'\n').map(|(at, _)| at + 1));
        if starts.last() != Some(&bytes.len()) {
            starts.push(bytes.len());
        }
        Self { bytes, starts }
    }

    /// How many lines it has.
    #[must_use]
    pub fn count(&self) -> u32 {
        u32::try_from(self.starts.len() - 1).unwrap_or(u32::MAX)
    }

    /// The line at a place between the hunks. None if the file has no such line, since it may have changed after the diff was made.
    #[must_use]
    pub fn line(&self, numbers: LineNumbers) -> Option<DiffLine> {
        let index = usize::try_from(numbers.new?).ok()?.checked_sub(1)?;
        let range: Range<usize> = *self.starts.get(index)?..*self.starts.get(index + 1)?;
        let (bytes, end) = match &self.bytes[range] {
            [bytes @ .., b'\r', b'\n'] => (bytes, EndOfLine::CrLf),
            [bytes @ .., b'\n'] => (bytes, EndOfLine::Lf),
            bytes => (bytes, EndOfLine::None),
        };
        Some(DiffLine { kind: LineKind::Context, numbers, bytes: bytes.to_vec(), end })
    }
}

#[cfg(test)]
#[path = "rows_tests.rs"]
mod tests;
