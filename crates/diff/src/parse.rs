//! Reading the text of `git diff --patch --full-index`.
//!
//! The caller has to shut out what a configuration can change in it: `--unified=3 --no-color --no-ext-diff --no-textconv --submodule=short
//! --src-prefix=a/ --dst-prefix=b/`. `diff.suppressBlankEmpty` is understood. Without `--unified`, `diff.context=0` would give hunks that
//! [`stage_patch`](crate::stage_patch) and [`discard_patch`](crate::discard_patch) refuse.
//!
//! **Which files to trust.** In `* Unmerged path <name>` Git writes the name as it is, without quotes. One with newlines in it can look like the diff of
//! another file. So a result counts only for a path that was asked for: the caller names the paths to Git and leaves out what comes for any other.
//!
//! Where a hunk ends is told by the counts in its header, never by how a line looks: a deleted line `-- a/x` is written `--- a/x`.
//!
//! **Type changes.** Where a file became a link or the like, Git writes its end and its beginning. They stay two [`FileDiff`]s of the same path, one
//! after the other, both [`ChangeKind::TypeChanged`]: the first has only an old mode, the second only a new one.
//!
//! **Merges.** A combined diff (`diff --cc`) compares one result with several parents. It is read as the difference to the **first** parent, in the
//! places Git chose to show: "ours" against the working tree in a conflict, the branch against the merge in the history. Lines that only
//! other parents had are left out, and hunks in which nothing differs from the first too. It doesn't tell when a file ends without a newline
//! and it can't be staged by lines. It is [`ChangeKind::Conflicted`] if its result is in no object yet, which is so during a merge. A file that is
//! gone from the working tree during a conflict is [`ChangeKind::Deleted`] here, since Git writes the same for a merge that deleted it: whether
//! there is a conflict is decided by the status, not by the diff.

use asya_for_git_model::{
    ChangeKind, DiffContent, DiffLine, EndOfLine, FileDiff, Hunk, LineKind, LineNumbers, NotShown, ObjectId, RepoPath,
};

use crate::names;

const SUBMODULE: u32 = 0o160_000;

/// How much of a diff is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// A file whose hunks have more bytes is [`NotShown::Large`]. To show it all the same, read it again with this raised to `bytes_max`.
    pub bytes_large: u64,
    /// A file whose hunks have more bytes is [`NotShown::TooLarge`].
    pub bytes_max: u64,
    /// A file with more lines in its hunks is [`NotShown::TooLarge`] too: short lines take many times their size in memory.
    pub lines_max: usize,
    /// Longer lines are told by `long_lines` and are cut when shown. They are whole in the result.
    pub line_max: usize,
}

impl Default for Limits {
    /// The sizes GitHub Desktop has. A million lines take about a hundred megabytes.
    fn default() -> Self {
        Self { bytes_large: 4_375_000, bytes_max: 70_000_000, lines_max: 1_000_000, line_max: 5_000 }
    }
}

/// Why a patch can't be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the diff can't be read at byte {at}: {kind}")]
pub struct ParseError {
    /// Where: the start of the line.
    pub at: usize,
    /// What is wrong there.
    pub kind: ParseErrorKind,
}

/// What is wrong in a patch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ParseErrorKind {
    /// It ends in the middle.
    #[error("it ends too early")]
    CutOff,
    /// Something else should stand there.
    #[error("this line is not expected here")]
    Unexpected,
    /// The name can't be read or would leave the repository.
    #[error("the name of the file is not usable")]
    Name,
    /// A number is none, too large or does not fit the lines.
    #[error("the numbers are wrong")]
    Number,
}

/// Reads a patch of any number of files.
///
/// # Errors
/// If it is not what Git writes or if it was cut off. Nothing is guessed: half a diff would be taken for the whole.
pub fn parse(bytes: &[u8], limits: &Limits) -> Result<Vec<FileDiff>, ParseError> {
    let mut lines = Lines { bytes, at: 0 };
    let mut files: Vec<FileDiff> = Vec::new();
    // Git says of a conflict that there is one and may give the diff to the working tree right after it.
    let mut unmerged = false;
    while let Some(line) = lines.peek()? {
        if line.is_empty() {
            lines.next()?;
            continue;
        }
        if let Some(name) = line.strip_prefix(b"* Unmerged path ") {
            let path = RepoPath::new(name).map_err(|_| lines.error(ParseErrorKind::Name))?;
            lines.next()?;
            files.push(FileDiff { path, from: None, kind: ChangeKind::Conflicted, modes: (None, None), content: DiffContent::Same });
            unmerged = true;
            continue;
        }
        let mut file = if let Some(names) = line.strip_prefix(b"diff --git ") {
            two_way(&mut lines, names, limits)?
        } else if let Some(name) = line.strip_prefix(b"diff --cc ").or_else(|| line.strip_prefix(b"diff --combined ")) {
            combined(&mut lines, name, limits)?
        } else {
            return Err(lines.error(ParseErrorKind::Unexpected));
        };
        if let Some(last) = files.last_mut()
            && last.path == file.path
        {
            if unmerged {
                file.kind = ChangeKind::Conflicted;
                files.pop();
            } else if last.kind == ChangeKind::Deleted && file.kind == ChangeKind::Added {
                last.kind = ChangeKind::TypeChanged;
                file.kind = ChangeKind::TypeChanged;
            }
        }
        unmerged = false;
        files.push(file);
    }
    Ok(files)
}

/// The lines of the patch. Git ends every one with a newline, so one without was cut off.
#[derive(Clone)]
struct Lines<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Lines<'a> {
    fn error(&self, kind: ParseErrorKind) -> ParseError {
        ParseError { at: self.at, kind }
    }

    fn peek(&self) -> Result<Option<&'a [u8]>, ParseError> {
        let rest = &self.bytes[self.at..];
        if rest.is_empty() {
            return Ok(None);
        }
        let end = rest.iter().position(|&byte| byte == b'\n').ok_or(self.error(ParseErrorKind::CutOff))?;
        Ok(Some(&rest[..end]))
    }

    fn next(&mut self) -> Result<Option<&'a [u8]>, ParseError> {
        let line = self.peek()?;
        self.at += line.map_or(0, |line| line.len() + 1);
        Ok(line)
    }

    /// Takes the next line if it starts so, and gives what follows.
    fn take(&mut self, start: &[u8]) -> Result<Option<&'a [u8]>, ParseError> {
        let rest = self.peek()?.and_then(|line| line.strip_prefix(start));
        if rest.is_some() {
            self.next()?;
        }
        Ok(rest)
    }
}

#[derive(Default)]
#[allow(clippy::struct_excessive_bools, reason = "each is a header line that is there or not")]
struct Headers {
    old_mode: Option<u32>,
    new_mode: Option<u32>,
    is_new: bool,
    is_deleted: bool,
    copied: bool,
    /// Whether its lines may name the commit of a submodule.
    submodule: bool,
    from: Option<Vec<u8>>,
    to: Option<Vec<u8>>,
}

fn two_way(lines: &mut Lines<'_>, header: &[u8], limits: &Limits) -> Result<FileDiff, ParseError> {
    let start = lines.at;
    let bad_name = ParseError { at: start, kind: ParseErrorKind::Name };
    lines.next()?;
    let headers = headers(lines)?;
    let mut written = None;
    let content = if let Some(old) = lines.take(b"--- ")? {
        let old = names::side(old, b"a/").ok_or(bad_name)?;
        let new = lines.take(b"+++ ")?.ok_or(lines.error(ParseErrorKind::Unexpected))?;
        written = names::side(new, b"b/").ok_or(bad_name)?.or(old);
        text(lines, false, headers.submodule, limits)?
    } else if let Some(rest) = lines.take(b"Binary files ")? {
        if !rest.ends_with(b" differ") {
            return Err(lines.error(ParseErrorKind::Unexpected));
        }
        DiffContent::Binary { old: None, new: None }
    } else if let Some(rest) = lines.take(b"GIT binary patch")? {
        if !rest.is_empty() {
            return Err(lines.error(ParseErrorKind::Unexpected));
        }
        let new = binary_block(lines)?.ok_or(lines.error(ParseErrorKind::Unexpected))?;
        let old = binary_block(lines)?.flatten();
        DiffContent::Binary { old: old.filter(|_| !headers.is_new), new: new.filter(|_| !headers.is_deleted) }
    } else if headers.is_new || headers.is_deleted {
        DiffContent::Text { hunks: Vec::new(), long_lines: false }
    } else {
        DiffContent::Same
    };
    // Its lines are all there is of a submodule with uncommitted changes, and they say what it is.
    let modes = match (headers.old_mode, headers.new_mode) {
        (None, None) if matches!(content, DiffContent::Submodule { .. }) => (Some(SUBMODULE), Some(SUBMODULE)),
        modes => modes,
    };
    let from = match (&headers.from, &headers.to) {
        (Some(from), Some(_)) => Some(RepoPath::new(from.clone()).map_err(|_| bad_name)?),
        (None, None) => None,
        _ => return Err(bad_name),
    };
    let name = headers.to.or(written).or_else(|| names::both(header)).ok_or(bad_name)?;
    let kind = match (headers.is_new, headers.is_deleted, from.is_some()) {
        (true, false, false) => ChangeKind::Added,
        (false, true, false) => ChangeKind::Deleted,
        (false, false, true) if headers.copied => ChangeKind::Copied,
        (false, false, true) => ChangeKind::Renamed,
        (false, false, false) => ChangeKind::Modified,
        _ => return Err(ParseError { at: start, kind: ParseErrorKind::Unexpected }),
    };
    Ok(FileDiff { path: RepoPath::new(name).map_err(|_| bad_name)?, from, kind, modes, content })
}

fn headers(lines: &mut Lines<'_>) -> Result<Headers, ParseError> {
    // Of a submodule with nothing but uncommitted changes Git writes neither mode nor ids, only the lines; any other text has an `index` line.
    let mut headers = Headers { submodule: true, ..Headers::default() };
    loop {
        let at = lines.clone();
        let number = |value| mode(value).ok_or(at.error(ParseErrorKind::Number));
        let name = |value| names::plain(value).ok_or(at.error(ParseErrorKind::Name));
        if let Some(value) = lines.take(b"old mode ")? {
            headers.old_mode = Some(number(value)?);
        } else if let Some(value) = lines.take(b"new mode ")? {
            headers.new_mode = Some(number(value)?);
        } else if let Some(value) = lines.take(b"deleted file mode ")? {
            headers.old_mode = Some(number(value)?);
            headers.is_deleted = true;
        } else if let Some(value) = lines.take(b"new file mode ")? {
            headers.new_mode = Some(number(value)?);
            headers.is_new = true;
        } else if let Some(value) = lines.take(b"rename from ")? {
            headers.from = Some(name(value)?);
        } else if let Some(value) = lines.take(b"rename to ")? {
            headers.to = Some(name(value)?);
        } else if let Some(value) = lines.take(b"copy from ")? {
            headers.from = Some(name(value)?);
            headers.copied = true;
        } else if let Some(value) = lines.take(b"copy to ")? {
            headers.to = Some(name(value)?);
        } else if let Some(value) = lines.take(b"index ")? {
            headers.submodule = match value.iter().position(|&byte| byte == b' ') {
                // It stands here only if both sides have the same.
                Some(space) => {
                    let mode = number(&value[space + 1..])?;
                    (headers.old_mode, headers.new_mode) = (Some(mode), Some(mode));
                    mode == SUBMODULE
                }
                None => [headers.old_mode, headers.new_mode].contains(&Some(SUBMODULE)),
            };
        } else if lines.take(b"similarity index ")?.is_none() && lines.take(b"dissimilarity index ")?.is_none() {
            return Ok(headers);
        }
    }
}

fn combined(lines: &mut Lines<'_>, header: &[u8], limits: &Limits) -> Result<FileDiff, ParseError> {
    let bad_name = lines.error(ParseErrorKind::Name);
    let path = names::plain(header).and_then(|name| RepoPath::new(name).ok()).ok_or(bad_name)?;
    lines.next()?;
    let mut modes = (None, None);
    let (mut unhashed, mut is_new, mut is_deleted) = (false, false, false);
    loop {
        let bad_mode = lines.error(ParseErrorKind::Number);
        let first = |value: &[u8]| value.split(|&byte| byte == b',').next().and_then(mode).ok_or(bad_mode);
        if let Some(value) = lines.take(b"index ")? {
            unhashed = value.rsplit(|&byte| byte == b'.').next().is_some_and(|id| !id.is_empty() && id.iter().all(|&byte| byte == b'0'));
        } else if let Some(value) = lines.take(b"mode ")? {
            let dots = value.windows(2).position(|pair| pair == b"..").ok_or(bad_mode)?;
            modes = (Some(first(&value[..dots])?), Some(first(&value[dots + 2..])?));
        } else if let Some(value) = lines.take(b"new file mode ")? {
            modes.1 = Some(first(value)?);
            is_new = true;
        } else if let Some(value) = lines.take(b"deleted file mode ")? {
            modes.0 = Some(first(value)?);
            is_deleted = true;
        } else {
            break;
        }
    }
    let content = if lines.take(b"Binary files differ")?.is_some() {
        DiffContent::Binary { old: None, new: None }
    } else if lines.take(b"--- ")?.is_some() {
        lines.take(b"+++ ")?.ok_or(lines.error(ParseErrorKind::Unexpected))?;
        text(lines, true, false, limits)?
    } else {
        DiffContent::Same
    };
    let kind = match (is_deleted, unhashed, is_new) {
        (true, _, _) => ChangeKind::Deleted,
        (_, true, _) => ChangeKind::Conflicted,
        (_, _, true) => ChangeKind::Added,
        _ => ChangeKind::Modified,
    };
    Ok(FileDiff { path, from: None, kind, modes, content })
}

fn mode(text: &[u8]) -> Option<u32> {
    if text.is_empty() || text.len() > 6 {
        return None;
    }
    text.iter().try_fold(0, |mode, &byte| matches!(byte, b'0'..=b'7').then(|| mode * 8 + u32::from(byte - b'0')))
}

fn number(text: &[u8]) -> Option<u64> {
    if text.is_empty() {
        return None;
    }
    text.iter().try_fold(0_u64, |number, &byte| {
        if !byte.is_ascii_digit() {
            return None;
        }
        number.checked_mul(10)?.checked_add(u64::from(byte - b'0'))
    })
}

/// One half of a binary patch. The outer option is empty if there is none, the inner one if it tells only how the bytes differ, not how many there are.
#[allow(clippy::option_option, reason = "no block and a block without a size are two answers")]
fn binary_block(lines: &mut Lines<'_>) -> Result<Option<Option<u64>>, ParseError> {
    let bad_size = lines.error(ParseErrorKind::Number);
    let size = if let Some(size) = lines.take(b"literal ")? {
        Some(number(size).ok_or(bad_size)?)
    } else if lines.take(b"delta ")?.is_some() {
        None
    } else {
        return Ok(None);
    };
    while !lines.next()?.ok_or(lines.error(ParseErrorKind::CutOff))?.is_empty() {}
    Ok(Some(size))
}

fn text(lines: &mut Lines<'_>, combined: bool, submodule: bool, limits: &Limits) -> Result<DiffContent, ParseError> {
    // Measured before anything is kept: a line of one byte takes many times its size in memory.
    let mut ahead = lines.clone();
    let measure = read_hunks(&mut ahead, combined, limits, None)?;
    let size = (ahead.at - lines.at) as u64;
    let not_shown = if size > limits.bytes_max || measure.lines > limits.lines_max {
        Some(NotShown::TooLarge(size))
    } else if size > limits.bytes_large {
        Some(NotShown::Large(size))
    } else {
        None
    };
    if let Some(not_shown) = not_shown {
        *lines = ahead;
        return Ok(DiffContent::NotShown(not_shown));
    }
    let mut hunks = Vec::new();
    read_hunks(lines, combined, limits, Some(&mut hunks))?;
    if submodule && let Some(content) = submodule_commits(&hunks) {
        return Ok(content);
    }
    Ok(DiffContent::Text { hunks, long_lines: measure.long_lines })
}

fn submodule_commits(hunks: &[Hunk]) -> Option<DiffContent> {
    let [hunk] = hunks else { return None };
    let (mut old, mut new) = (None, None);
    for line in &hunk.lines {
        let id = line.bytes.strip_prefix(b"Subproject commit ")?;
        let id = id.strip_suffix(b"-dirty").unwrap_or(id);
        let id = ObjectId::parse(std::str::from_utf8(id).ok()?).ok()?;
        match line.kind {
            LineKind::Deleted => old = Some(id),
            LineKind::Added => new = Some(id),
            LineKind::Context => return None,
        }
    }
    Some(DiffContent::Submodule { old, new })
}

struct HunkHeader<'a> {
    /// First line and count, one for each parent.
    old: Vec<(u32, u32)>,
    new: (u32, u32),
    heading: &'a [u8],
}

fn hunk_header(line: &[u8]) -> Option<HunkHeader<'_>> {
    let signs = line.iter().take_while(|&&byte| byte == b'@').count();
    let (marker, mut rest) = line.split_at(signs);
    let mut range = |sign: &[u8]| {
        rest = rest.strip_prefix(b" ")?.strip_prefix(sign)?;
        let end = rest.iter().position(|&byte| byte == b' ')?;
        let mut numbers = rest[..end].splitn(2, |&byte| byte == b',');
        rest = &rest[end..];
        let first = u32::try_from(number(numbers.next()?)?).ok()?;
        let count = numbers.next().map_or(Some(1), |count| u32::try_from(number(count)?).ok())?;
        // The numbers of its lines, and the one after them, must exist.
        first.checked_add(count)?;
        (first > 0 || count == 0).then_some((first, count))
    };
    let mut old = Vec::new();
    for _ in 1..signs {
        old.push(range(b"-")?);
    }
    let new = range(b"+")?;
    let rest = rest.strip_prefix(b" ")?.strip_prefix(marker)?;
    let heading = if rest.is_empty() { rest } else { rest.strip_prefix(b" ")? };
    Some(HunkHeader { old, new, heading })
}

/// What the lines of a file are like.
#[derive(Clone, Copy, Default)]
struct Measure {
    lines: usize,
    /// One is longer than the limit.
    long_lines: bool,
}

/// Reads hunks as long as there are some, and keeps them if there is a place for them.
fn read_hunks(lines: &mut Lines<'_>, combined: bool, limits: &Limits, mut out: Option<&mut Vec<Hunk>>) -> Result<Measure, ParseError> {
    let mut measure = Measure::default();
    while let Some(line) = lines.peek()?.filter(|line| line.starts_with(b"@@")) {
        let header = hunk_header(line)
            .filter(|header| if combined { header.old.len() > 1 } else { header.old.len() == 1 })
            .ok_or(lines.error(ParseErrorKind::Number))?;
        lines.next()?;
        let mut kept = Vec::new();
        read_lines(lines, &header, limits, &mut measure, out.is_some().then_some(&mut kept))?;
        if let Some(out) = &mut out
            && (!combined || kept.iter().any(|line| line.kind != LineKind::Context))
        {
            out.push(Hunk { old: header.old[0], new: header.new, heading: header.heading.to_vec(), lines: kept });
        }
    }
    Ok(measure)
}

fn read_lines(
    lines: &mut Lines<'_>,
    header: &HunkHeader<'_>,
    limits: &Limits,
    measure: &mut Measure,
    mut out: Option<&mut Vec<DiffLine>>,
) -> Result<(), ParseError> {
    let parents = header.old.len();
    let mut old_left: Vec<u32> = header.old.iter().map(|range| range.1).collect();
    let mut new_left = header.new.1;
    let (mut old_number, mut new_number) = (header.old[0].0, header.new.0);
    while new_left > 0 || old_left.iter().any(|&left| left > 0) {
        let unexpected = lines.error(ParseErrorKind::Unexpected);
        let wrong_count = lines.error(ParseErrorKind::Number);
        let line = lines.next()?.ok_or(lines.error(ParseErrorKind::CutOff))?;
        // With `diff.suppressBlankEmpty` an empty line that did not change has no sign. Combined diffs don't have that.
        let (signs, bytes) =
            if line.is_empty() && parents == 1 { (line, line) } else { line.split_at_checked(parents).ok_or(unexpected)? };
        let deleted = signs.contains(&b'-');
        for (index, left) in old_left.iter_mut().enumerate() {
            match signs.get(index).unwrap_or(&b' ') {
                b' ' if deleted => {}
                b'+' if !deleted => {}
                b'-' | b' ' => *left = left.checked_sub(1).ok_or(wrong_count)?,
                _ => return Err(unexpected),
            }
        }
        if !deleted {
            new_left = new_left.checked_sub(1).ok_or(wrong_count)?;
        }
        let kind = match signs.first() {
            Some(b'-') => LineKind::Deleted,
            Some(b'+') => LineKind::Added,
            _ if deleted => continue,
            _ => LineKind::Context,
        };
        measure.lines += 1;
        measure.long_lines |= bytes.len() > limits.line_max;
        let mut numbers = LineNumbers { old: None, new: None };
        if kind != LineKind::Added {
            numbers.old = Some(old_number);
            old_number += 1;
        }
        if kind != LineKind::Deleted {
            numbers.new = Some(new_number);
            new_number += 1;
        }
        // "\ No newline at end of file", in whatever language.
        let (bytes, end) = if lines.take(b"\\ ")?.is_some() {
            (bytes, EndOfLine::None)
        } else if let Some(bytes) = bytes.strip_suffix(b"\r") {
            (bytes, EndOfLine::CrLf)
        } else {
            (bytes, EndOfLine::Lf)
        };
        if let Some(out) = &mut out {
            out.push(DiffLine { kind, numbers, bytes: bytes.to_vec(), end });
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "parse_tests.rs"]
mod tests;
