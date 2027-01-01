//! One diff as it is drawn: rows by window, each with its text, colours, changed words and what is chosen.

use std::{collections::HashMap, ops::Range, sync::Arc};

use asya_for_git_diff::{
    Class, Encodings, Expand, Language, LexState, Mark, Matches, Place, Row, Rows, ShownLine, TextOptions, View, WholeFile, changed_words,
    paired_lines, search,
};
use asya_for_git_git::ReadDiff;
use asya_for_git_model::{DiffContent, DiffLine, EndOfLine, FileDiff, Hunk, LineKind, LineNumbers};

/// After so many lines nothing is coloured: nobody reads that far, and it would take a moment.
const COLOURED: usize = 200_000;
/// So many places are found at most.
const FOUND: usize = 10_000;
/// A longer line is not copied: it would fill the memory of whoever takes it.
const COPIED: usize = 16 * 1024 * 1024;

/// A line of one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffCell {
    /// What it is.
    pub kind: LineKind,
    /// Its numbers.
    pub numbers: LineNumbers,
    /// What is shown, as plain text. All places below are bytes of it.
    pub text: String,
    /// Its colours.
    pub colours: Vec<(Range<usize>, Class)>,
    /// What changed in it, if another line took its place.
    pub words: Vec<Range<usize>>,
    /// What can't be seen and was written out.
    pub marks: Vec<Mark>,
    /// So many bytes of it are not shown.
    pub cut: usize,
    /// The file ends here without a line break.
    pub has_no_end: bool,
    /// Its hunk and its place there, for choosing it. None for a line between the hunks.
    pub place: Option<(usize, usize)>,
}

/// A row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffRow {
    /// The head of a hunk, and where to expand.
    Head {
        /// The hunk under it; none under the last one.
        hunk: Option<usize>,
        /// For [`DiffView::expand`].
        gap: usize,
        /// How many lines are hidden. None if that is not known.
        hidden: Option<u32>,
        /// What stands beside it: often the function.
        heading: String,
    },
    /// A line, in one column.
    Line(DiffCell),
    /// The old and the new one beside each other.
    Pair(Option<DiffCell>, Option<DiffCell>),
}

/// How it is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiffLook {
    /// In one column or two.
    pub view: View,
    /// How many letters a tab is wide.
    pub tab_width: usize,
}

/// A diff. It is made on a thread for such work and is then quick to ask.
#[derive(Debug, Clone)]
pub struct DiffView {
    diff: Arc<ReadDiff>,
    rows: Rows,
    whole: Option<Arc<WholeFile>>,
    encodings: Encodings,
    text: TextOptions,
    language: Option<&'static Language>,
    /// For each line of each hunk, what was open before it in the old and the new file.
    open: Vec<Vec<(LexState, LexState)>>,
    /// The same for each line of the whole new file.
    open_in_file: Vec<LexState>,
    /// For each hunk, which line took the place of which, both ways.
    pairs: Vec<HashMap<usize, usize>>,
}

fn hunks(file: &FileDiff) -> &[Hunk] {
    match &file.content {
        DiffContent::Text { hunks, .. } => hunks,
        _ => &[],
    }
}

impl DiffView {
    pub(crate) fn new(diff: Arc<ReadDiff>, whole: Option<Arc<WholeFile>>, look: DiffLook) -> Self {
        let file = diff.file();
        let hunks = hunks(file);
        let encodings = Encodings::of_hunks(hunks);
        let lines = hunks.iter().map(|hunk| hunk.lines.len()).sum::<usize>() + whole.as_ref().map_or(0, |whole| whole.count() as usize);
        let language = Language::of(&file.path).filter(|_| lines <= COLOURED);
        let open_in_file = match (language, &whole) {
            (Some(language), Some(whole)) => open_in_file(language, whole, encodings),
            _ => Vec::new(),
        };
        let open = language.map_or_else(Vec::new, |language| {
            let begin = |hunk: &Hunk| hunk.lines.iter().find_map(|line| at(&open_in_file, line.numbers)).unwrap_or_default();
            hunks.iter().map(|hunk| open_in_hunk(language, hunk, encodings, begin(hunk))).collect()
        });
        let both_ways = |hunk: &Hunk| paired_lines(&hunk.lines).into_iter().flat_map(|(old, new)| [(old, new), (new, old)]).collect();
        let pairs = hunks.iter().map(both_ways).collect();
        let rows = Rows::new(file, look.view, whole.as_ref().map(|whole| whole.count()));
        let text = TextOptions { tab_width: look.tab_width.max(1), ..TextOptions::default() };
        Self { rows, whole, encodings, text, language, open, open_in_file, pairs, diff }
    }

    /// The file, what happened to it, and what there is to show when it is no text.
    #[must_use]
    pub fn file(&self) -> &FileDiff {
        self.diff.file()
    }

    pub(crate) fn diff(&self) -> &Arc<ReadDiff> {
        &self.diff
    }

    /// Whether single lines can be chosen or discarded.
    #[must_use]
    pub fn has_lines_to_choose(&self) -> bool {
        self.diff.lines_can_be_chosen()
    }

    /// The command that discards lines of exactly this diff, for each hunk their places.
    #[must_use]
    pub fn discard(&self, lines: Vec<Vec<usize>>) -> crate::Command {
        crate::Command::DiscardLines { diff: Arc::clone(&self.diff), lines, for_good: false }
    }

    /// How many rows there are.
    #[must_use]
    pub fn count(&self) -> usize {
        self.rows.count()
    }

    /// The rows from one on, as many as there are up to `count`.
    #[must_use]
    pub fn window(&self, from: usize, count: usize) -> Vec<DiffRow> {
        self.rows.window(from, count).filter_map(|row| self.row(row)).collect()
    }

    fn row(&self, row: Row) -> Option<DiffRow> {
        Some(match row {
            Row::Head { hunk, gap, hidden } => {
                let heading = hunk.and_then(|hunk| hunks(self.file()).get(hunk)).map(|hunk| {
                    let text = self.encodings.new.decode(&hunk.heading);
                    ShownLine::new(&text, &self.text).text
                });
                DiffRow::Head { hunk, gap, hidden, heading: heading.unwrap_or_default() }
            }
            Row::Line(place) => DiffRow::Line(self.cell(place)?),
            Row::Pair { left, right } => DiffRow::Pair(left.and_then(|place| self.cell(place)), right.and_then(|place| self.cell(place))),
        })
    }

    fn cell(&self, place: Place) -> Option<DiffCell> {
        match place {
            Place::Hunk { hunk, line } => {
                let lines = &hunks(self.file()).get(hunk)?.lines;
                let this = lines.get(line)?;
                let partner = self.pairs.get(hunk).and_then(|pairs| pairs.get(&line)).and_then(|&other| lines.get(other));
                let (old, new) = self.open.get(hunk).and_then(|open| open.get(line)).copied().unwrap_or_default();
                let open = at(&self.open_in_file, this.numbers).unwrap_or(new);
                let mut cell = self.drawn(this, partner, if this.kind == LineKind::Deleted { old } else { open });
                cell.place = Some((hunk, line));
                Some(cell)
            }
            Place::File(numbers) => {
                let line = self.whole.as_ref()?.line(numbers)?;
                Some(self.drawn(&line, None, at(&self.open_in_file, numbers).unwrap_or_default()))
            }
        }
    }

    fn drawn(&self, line: &DiffLine, partner: Option<&DiffLine>, open: LexState) -> DiffCell {
        let text = self.encodings.decode(line);
        let other = partner.map(|partner| (self.encodings.decode(partner), partner.end));
        // Where only the end of the line is another one, that is what has to be seen.
        let is_same = other.as_ref().is_some_and(|(other, end)| *other == text && *end != line.end);
        let shown = if is_same { ShownLine::with_end(&text, line.end, &self.text) } else { ShownLine::new(&text, &self.text) };
        let words = match (&other, line.kind) {
            (Some((new, _)), LineKind::Deleted) => changed_words(&text, new).0,
            (Some((old, _)), LineKind::Added) => changed_words(old, &text).1,
            _ => Vec::new(),
        };
        let place = |range: &Range<usize>| shown.span(range).map(|span| span.range);
        let colours = self.language.map(|language| language.colour(&text, open).0).unwrap_or_default();
        DiffCell {
            kind: line.kind,
            numbers: line.numbers,
            colours: colours.iter().filter_map(|part| Some((place(&part.range)?, part.class))).collect(),
            words: words.iter().filter_map(|span| place(&span.range)).collect(),
            cut: shown.cut,
            has_no_end: line.end == EndOfLine::None,
            place: None,
            text: shown.text,
            marks: shown.marks,
        }
    }

    /// Shows more lines of a gap. Gives whether anything changed.
    pub fn expand(&mut self, gap: usize, how: Expand) -> bool {
        self.rows.expand(gap, how)
    }

    /// Shows the whole file, or only what changed again.
    pub fn expand_all(&mut self, is_whole: bool) {
        if is_whole {
            self.rows.expand_all();
        } else {
            self.rows.collapse();
        }
    }

    /// Changes between one column and two.
    pub fn set_view(&mut self, view: View) {
        self.rows.set_view(view);
    }

    /// Changes the width of a tab.
    pub fn set_tab_width(&mut self, letters: usize) {
        self.text.tab_width = letters.max(1);
    }

    /// The row with this line of a hunk.
    #[must_use]
    pub fn row_of(&self, hunk: usize, line: usize) -> Option<usize> {
        self.rows.row_of(hunk, line)
    }

    /// The places of the changed lines of a hunk, for choosing all of it.
    #[must_use]
    pub fn lines_of(&self, hunk: usize) -> Vec<usize> {
        let changed = |hunk: &Hunk| (0..hunk.lines.len()).filter(|&line| hunk.lines[line].kind != LineKind::Context).collect();
        hunks(self.file()).get(hunk).map(changed).unwrap_or_default()
    }

    /// Finds text in the rows that are there now. A diff can be large, so this belongs on a thread for such work.
    #[must_use]
    pub fn search(&self, text: &str) -> Matches {
        search(&self.rows, hunks(self.file()), self.whole.as_deref(), self.encodings, text, FOUND)
    }

    /// What is copied of a line of a hunk: its text as it is, without what was made visible.
    #[must_use]
    pub fn copied(&self, hunk: usize, line: usize) -> Option<String> {
        self.copied_whole(hunks(self.file()).get(hunk)?.lines.get(line)?)
    }

    /// The same for any line that [`DiffView::window`] gave, by its [`DiffCell::place`] and [`DiffCell::numbers`]: also one between the hunks, and all of one of which only
    /// the start is shown. None if it is longer than 16 MiB; then nothing should be copied, for a part would be taken for the whole.
    #[must_use]
    pub fn text_of(&self, place: Option<(usize, usize)>, numbers: LineNumbers) -> Option<String> {
        match place {
            Some((hunk, line)) => self.copied(hunk, line),
            None => self.copied_whole(&self.whole.as_ref()?.line(numbers)?),
        }
    }

    fn copied_whole(&self, line: &DiffLine) -> Option<String> {
        (line.bytes.len() <= COPIED).then(|| self.encodings.decode(line).into_owned())
    }
}

/// What is open before a line of the new file.
fn at(open: &[LexState], numbers: LineNumbers) -> Option<LexState> {
    open.get((numbers.new? as usize).checked_sub(1)?).copied()
}

fn open_in_file(language: &'static Language, whole: &WholeFile, encodings: Encodings) -> Vec<LexState> {
    let mut state = LexState::default();
    let mut open = Vec::with_capacity(whole.count() as usize);
    for number in 1..=whole.count() {
        open.push(state);
        if let Some(line) = whole.line(LineNumbers { old: None, new: Some(number) }) {
            state = language.colour(&encodings.new.decode(&line.bytes), state).1;
        }
    }
    open
}

fn open_in_hunk(language: &'static Language, hunk: &Hunk, encodings: Encodings, begin: LexState) -> Vec<(LexState, LexState)> {
    let (mut old, mut new) = (begin, begin);
    let mut open = Vec::with_capacity(hunk.lines.len());
    for line in &hunk.lines {
        open.push((old, new));
        let text = encodings.decode(line);
        if line.kind != LineKind::Added {
            old = language.colour(&text, old).1;
        }
        if line.kind != LineKind::Deleted {
            new = language.colour(&text, new).1;
        }
    }
    open
}
