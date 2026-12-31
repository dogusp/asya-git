//! Writing the patch of the chosen lines.
//!
//! Both patches are for `git apply` without `--unidiff-zero`, and the diff has to have lines of context (`--unified=3`): without them `git apply` can
//! put lines in the wrong place and say nothing. The caller adds `--whitespace=nowarn`, since `apply.whitespace=fix` in somebody's
//! configuration would change what is staged.
//!
//! - Staging starts from the old file: a chosen line is applied, a deleted line that is not chosen stays as context, an added one is left out.
//! - Discarding starts from the new file: a chosen line is taken back, an added line that is not chosen stays as context, a deleted one is left out.
//!
//! What is chosen by lines brings the name and the mode along when it is staged, since the lines have no other place to go. Discarding lines leaves both
//! as they are; only discarding all of the file takes them back too. A new file of which only some lines are staged is still new, and a
//! deleted one of which only some lines are staged is a changed one, because it still has lines.
//!
//! **The last line.** A file without a newline at its end can only end so. If a chosen line comes after such a line, that line gets the newline
//! the lines around it have; without it both would become one.

use asya_for_git_model::{ChangeKind, Chosen, DiffContent, EndOfLine, FileDiff, Hunk, LineKind, RepoPath};

use crate::names::quoted;

/// Why there is no patch of these lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PatchError {
    /// It has no lines that could be chosen: it is binary, a submodule, too large, or in a conflict.
    #[error("this file can't be taken by lines")]
    NoLines,
    /// It can only be taken as a whole: some lines of a link or of a file that became one, or all of a copy that is to be discarded.
    #[error("this file can only be taken as a whole")]
    WholeOnly,
    /// The diff was made without lines of context, so nobody can tell where its lines belong.
    #[error("this diff has no lines around its changes")]
    NoContext,
    /// The choice was made for another diff.
    #[error("the chosen lines are not those of this diff")]
    OtherDiff,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    Stage,
    Discard,
}

/// The patch that puts the chosen lines into the index, for `git apply --cached`. None if there is nothing to do.
///
/// It loses nothing: the working tree stays as it is. A patch goes in whole or not at all. Of a change of type, both parts go one after the
/// other in one patch.
///
/// # Errors
/// If the file or this choice can't be taken by lines.
pub fn stage_patch(file: &FileDiff, chosen: &Chosen) -> Result<Option<Vec<u8>>, PatchError> {
    patch(file, chosen, Way::Stage)
}

/// The patch that takes the chosen lines back out of the working tree, for `git apply`. None if there is nothing to do.
///
/// Applying it **loses the chosen lines**: the caller keeps the file first. The diff must be the one between the index and the working tree
/// or, if nothing is staged, between the last commit and the working tree. Of a change of type, the second part goes first.
///
/// `git apply` also takes a place further up or down where the lines around the change are the same. If the file changed since the diff was
/// made, it could take the same words out of another function. So right before applying, the caller compares the file with the one the diff
/// was made of, and refuses if they differ.
///
/// # Errors
/// If the file or this choice can't be taken by lines.
pub fn discard_patch(file: &FileDiff, chosen: &Chosen) -> Result<Option<Vec<u8>>, PatchError> {
    patch(file, chosen, Way::Discard)
}

fn patch(file: &FileDiff, chosen: &Chosen, way: Way) -> Result<Option<Vec<u8>>, PatchError> {
    let hunks: &[Hunk] = match &file.content {
        _ if file.kind == ChangeKind::Conflicted => return Err(PatchError::NoLines),
        DiffContent::Text { hunks, .. } => hunks,
        DiffContent::Same => &[],
        DiffContent::Binary { .. } | DiffContent::Submodule { .. } | DiffContent::NotShown(_) => return Err(PatchError::NoLines),
    };
    let choice = Choice::new(hunks, chosen)?;
    if choice.nothing {
        return Ok(None);
    }
    let by_lines = matches!(chosen, Chosen::Lines(_));
    let old = Version { gone: file.kind == ChangeKind::Added || is_half(file, file.modes.0), mode: file.modes.0 };
    let new = Version { gone: file.kind == ChangeKind::Deleted || is_half(file, file.modes.1), mode: file.modes.1 };
    let before = file.from.as_ref().unwrap_or(&file.path);
    if !file.has_lines_to_choose() && !choice.everything {
        return Err(PatchError::WholeOnly);
    }
    if hunks.iter().any(lacks_context) {
        return Err(PatchError::NoContext);
    }
    let (from, to, from_name, to_name) = match way {
        Way::Stage => (old, new, before, &file.path),
        Way::Discard if by_lines => (new, old, &file.path, &file.path),
        Way::Discard if file.kind == ChangeKind::Copied => return Err(PatchError::WholeOnly),
        Way::Discard => (new, old, &file.path, before),
    };

    let mut out = Vec::new();
    line(&mut out, b"diff --git ", &[&quoted(b"a/", from_name.as_bytes()), b" ", &quoted(b"b/", to_name.as_bytes())]);
    let ends = to.gone && choice.everything;
    let mut changed = true;
    if from.gone {
        line(&mut out, b"new file mode ", &[&to.octal()]);
    } else if ends {
        line(&mut out, b"deleted file mode ", &[&from.octal()]);
    } else {
        changed = false;
        if let (Some(from), Some(to)) = (from.mode, to.mode)
            && from != to
            && !(by_lines && way == Way::Discard)
        {
            line(&mut out, b"old mode ", &[format!("{from:06o}").as_bytes()]);
            line(&mut out, b"new mode ", &[format!("{to:06o}").as_bytes()]);
            changed = true;
        }
        if from_name != to_name {
            let (first, second): (&[u8], &[u8]) =
                if file.kind == ChangeKind::Copied { (b"copy from ", b"copy to ") } else { (b"rename from ", b"rename to ") };
            line(&mut out, first, &[&quoted(b"", from_name.as_bytes())]);
            line(&mut out, second, &[&quoted(b"", to_name.as_bytes())]);
            changed = true;
        }
    }

    let mut lines = Vec::new();
    let mut moved = 0;
    for (hunk, chosen) in hunks.iter().zip(&choice.lines) {
        write_hunk(&mut lines, hunk, chosen, way, &mut moved);
    }
    if !lines.is_empty() {
        name_line(&mut out, b"--- ", b"a/", (!from.gone).then_some(from_name));
        name_line(&mut out, b"+++ ", b"b/", (!ends).then_some(to_name));
        out.append(&mut lines);
        changed = true;
    }
    Ok(changed.then_some(out))
}

/// Whether a hunk starts with a change although lines stand before it. Only at the start of a file nothing can stand there: then both sides start at
/// their first line, or before it if they have none.
fn lacks_context(hunk: &Hunk) -> bool {
    let has_lines_before = |(first, count): (u32, u32)| first > u32::from(count > 0);
    hunk.lines.first().is_some_and(|line| line.kind != LineKind::Context) && (has_lines_before(hunk.old) || has_lines_before(hunk.new))
}

/// Whether this side has no file, in one of the two parts of a change of type.
fn is_half(file: &FileDiff, mode: Option<u32>) -> bool {
    file.kind == ChangeKind::TypeChanged && mode.is_none()
}

#[derive(Clone, Copy)]
struct Version {
    gone: bool,
    mode: Option<u32>,
}

impl Version {
    fn octal(self) -> Vec<u8> {
        format!("{:06o}", self.mode.unwrap_or(0o100_644)).into_bytes()
    }
}

/// Which lines are chosen, for each line of each hunk.
struct Choice {
    lines: Vec<Vec<bool>>,
    everything: bool,
    nothing: bool,
}

impl Choice {
    fn new(hunks: &[Hunk], chosen: &Chosen) -> Result<Self, PatchError> {
        let places = match chosen {
            Chosen::All => {
                let lines = hunks.iter().map(|hunk| hunk.lines.iter().map(|line| line.kind != LineKind::Context).collect()).collect();
                return Ok(Self { lines, everything: true, nothing: false });
            }
            Chosen::Nothing => return Ok(Self { lines: Vec::new(), everything: false, nothing: true }),
            Chosen::Lines(places) => places,
        };
        if places.len() != hunks.len() {
            return Err(PatchError::OtherDiff);
        }
        let mut lines = Vec::with_capacity(hunks.len());
        let (mut everything, mut nothing) = (true, true);
        for (hunk, places) in hunks.iter().zip(places) {
            let mut taken = vec![false; hunk.lines.len()];
            for &place in places {
                if hunk.lines.get(place).is_none_or(|line| line.kind == LineKind::Context) {
                    return Err(PatchError::OtherDiff);
                }
                taken[place] = true;
                nothing = false;
            }
            everything &= hunk.lines.iter().zip(&taken).all(|(line, &taken)| taken || line.kind == LineKind::Context);
            lines.push(taken);
        }
        Ok(Self { lines, everything, nothing })
    }
}

/// Writes what is chosen of a hunk. `moved` is by how many lines the hunks before it moved the ones after them.
fn write_hunk(out: &mut Vec<u8>, hunk: &Hunk, chosen: &[bool], way: Way, moved: &mut i64) {
    if !chosen.contains(&true) {
        return;
    }
    let (start, removed) = match way {
        Way::Stage => (hunk.old, LineKind::Deleted),
        Way::Discard => (hunk.new, LineKind::Added),
    };
    // Whether a line stands in the file the patch is applied to, and whether it stands in the result.
    let sides = |index: usize| {
        let kind = hunk.lines[index].kind;
        match (kind == LineKind::Context, kind == removed, chosen[index]) {
            (true, _, _) | (_, true, false) => (true, true),
            (_, true, true) => (true, false),
            (_, false, chosen) => (false, chosen),
        }
    };
    let last = (0..hunk.lines.len()).rfind(|&index| sides(index).1);
    let usual_end = hunk.lines.iter().map(|line| line.end).find(|&end| end != EndOfLine::None).unwrap_or(EndOfLine::Lf);

    let mut body = Vec::new();
    let (mut from_count, mut to_count) = (0_u32, 0_u32);
    for (index, line) in hunk.lines.iter().enumerate() {
        let (from, to) = sides(index);
        from_count += u32::from(from);
        to_count += u32::from(to);
        let end = if line.end == EndOfLine::None && Some(index) != last { usual_end } else { line.end };
        match (from, to) {
            (true, true) if end == line.end => body_line(&mut body, b' ', &line.bytes, end),
            (true, true) => {
                body_line(&mut body, b'-', &line.bytes, line.end);
                body_line(&mut body, b'+', &line.bytes, end);
            }
            (true, false) => body_line(&mut body, b'-', &line.bytes, line.end),
            (false, true) => body_line(&mut body, b'+', &line.bytes, end),
            (false, false) => {}
        }
    }
    // Of no lines Git writes the number of the line before them.
    let first = i64::from(start.0) + i64::from(from_count == 0);
    let to_start = (first + *moved - i64::from(to_count == 0)).max(0);
    *moved += i64::from(to_count) - i64::from(from_count);
    out.extend_from_slice(format!("@@ -{},{from_count} +{to_start},{to_count} @@\n", start.0).as_bytes());
    out.append(&mut body);
}

fn body_line(out: &mut Vec<u8>, sign: u8, bytes: &[u8], end: EndOfLine) {
    out.push(sign);
    out.extend_from_slice(bytes);
    out.extend_from_slice(match end {
        EndOfLine::Lf => b"\n",
        EndOfLine::CrLf => b"\r\n",
        EndOfLine::None => b"\n\\ No newline at end of file\n",
    });
}

fn line(out: &mut Vec<u8>, start: &[u8], parts: &[&[u8]]) {
    out.extend_from_slice(start);
    for part in parts {
        out.extend_from_slice(part);
    }
    out.push(b'\n');
}

fn name_line(out: &mut Vec<u8>, start: &[u8], prefix: &[u8], path: Option<&RepoPath>) {
    match path {
        Some(path) => {
            let tab: &[u8] = if path.as_bytes().contains(&b' ') { b"\t" } else { b"" };
            line(out, start, &[&quoted(prefix, path.as_bytes()), tab]);
        }
        None => line(out, start, &[b"/dev/null"]),
    }
}

#[cfg(test)]
#[path = "patch_tests.rs"]
mod tests;
