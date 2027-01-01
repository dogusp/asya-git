//! What is said of a diff: what there is to see, and the words beside it.

use asya_for_git_core::DiffView;
use asya_for_git_model::{ChangeKind, DiffContent, Failure, FailureKind, FileDiff, Hunk, LineKind, NotShown};

/// What the view shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum State {
    /// No file is looked at.
    #[default]
    Nothing,
    Loading,
    Text,
    /// Words alone: only the name changed, an empty file, a submodule, a file that is no text.
    Words,
    Picture,
    /// It is shown when asked for.
    Large,
    /// A clone without all contents does not have these yet.
    Missing,
    Failed,
}

impl State {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Nothing => "nothing",
            Self::Loading => "loading",
            Self::Text => "text",
            Self::Words => "words",
            Self::Picture => "picture",
            Self::Large => "large",
            Self::Missing => "missing",
            Self::Failed => "failed",
        }
    }
}

/// The words.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct About {
    pub(crate) state: State,
    /// In the middle of the view when there are no rows.
    pub(crate) title: String,
    pub(crate) text: String,
    /// Git's own, under "Details".
    pub(crate) details: String,
    /// Lines under the head: what else changed, and what is not shown.
    pub(crate) notes: Vec<String>,
}

/// What Qt can draw, by the ends of names. An SVG is a text and is shown as one.
const PICTURES: [&str; 8] = ["png", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "jfif"];

/// A size for people.
pub(crate) fn size(bytes: u64) -> String {
    let mut step = 1_u64;
    for unit in ["KB", "MB", "GB"] {
        let next = step * 1024;
        if bytes < 1024 {
            break;
        }
        if bytes < next * 1024 || unit == "GB" {
            let tenths = (u128::from(bytes) * 10 / u128::from(next)).to_string();
            let (whole, tenth) = tenths.split_at(tenths.len() - 1);
            return format!("{whole}.{tenth} {unit}");
        }
        step = next;
    }
    if bytes == 1 { "1 byte".to_owned() } else { format!("{bytes} bytes") }
}

/// Of one diff. `is_hiding` says that changes of whitespace are hidden.
pub(crate) fn about(view: &DiffView, is_hiding: bool) -> About {
    of_file(view.file(), is_hiding)
}

fn of_file(file: &FileDiff, is_hiding: bool) -> About {
    let mut notes = Vec::new();
    if let Some(from) = &file.from {
        let word = if file.kind == ChangeKind::Copied { "Copied" } else { "Renamed" };
        notes.push(format!("{word} from {from}"));
    }
    notes.extend(mode_words(file.modes));
    let words = |title: &str, text: String| About { state: State::Words, title: title.to_owned(), text, ..About::default() };
    let mut about = match &file.content {
        DiffContent::Text { hunks, .. } if hunks.is_empty() => nothing(file, is_hiding),
        DiffContent::Text { hunks, long_lines } => {
            if let Some((old, new)) = large_file(hunks) {
                words("Kept with Git LFS", sizes(old, new))
            } else {
                if *long_lines {
                    notes.push("Very long lines are cut. The whole file opens in your editor.".to_owned());
                }
                if is_hiding {
                    notes.push("Changes of nothing but whitespace are hidden, so lines can't be chosen.".to_owned());
                }
                About { state: State::Text, ..About::default() }
            }
        }
        DiffContent::Binary { old, new } => {
            let is_picture = file.path.extension().is_some_and(|end| PICTURES.contains(&end.to_lowercase().as_str()));
            let words = words("This file is not text", sizes(*old, *new));
            About { state: if is_picture { State::Picture } else { State::Words }, ..words }
        }
        DiffContent::Submodule { old, new } => match (old, new) {
            (Some(old), Some(new)) if old == new => words("Submodule", "There are changes in it that are not committed there.".to_owned()),
            (Some(old), Some(new)) => words("Submodule", format!("Its commit was {} and is {} now.", old.short(), new.short())),
            (None, Some(new)) => words("Submodule added", format!("At commit {}.", new.short())),
            (Some(old), None) => words("Submodule removed", format!("It was at commit {}.", old.short())),
            (None, None) => words("Submodule", String::new()),
        },
        DiffContent::NotShown(NotShown::Large(bytes)) => About {
            state: State::Large,
            title: "This diff is large".to_owned(),
            text: format!("It has {}. Showing it can take a moment.", size(*bytes)),
            ..About::default()
        },
        DiffContent::NotShown(NotShown::TooLarge(bytes)) => {
            words("This diff is too large to show", format!("It has {}. The file opens in your editor.", size(*bytes)))
        }
        DiffContent::Same => nothing(file, is_hiding),
    };
    about.notes = notes;
    about
}

fn nothing(file: &FileDiff, is_hiding: bool) -> About {
    let (title, text) = match file.kind {
        ChangeKind::Added => ("This file is empty", ""),
        ChangeKind::Deleted => ("This file was empty", ""),
        ChangeKind::Renamed | ChangeKind::Copied => ("The text is the same", "Only the name is another one."),
        _ if file.modes.0 != file.modes.1 => ("The text is the same", ""),
        _ if is_hiding => ("Only whitespace changed", "Such changes are hidden at the moment."),
        _ => ("Nothing differs", ""),
    };
    About { state: State::Words, title: title.to_owned(), text: text.to_owned(), ..About::default() }
}

/// For a file of which git gives no diff at all.
pub(crate) fn no_diff(is_hiding: bool) -> About {
    let text = if is_hiding { "Changes of nothing but whitespace are hidden at the moment." } else { "" };
    About { state: State::Words, title: "Nothing differs".to_owned(), text: text.to_owned(), ..About::default() }
}

/// It could not be read.
pub(crate) fn failed(failure: &Failure) -> About {
    let (state, title) = match failure.kind {
        FailureKind::ContentMissing => (State::Missing, "The contents are not here yet"),
        _ => (State::Failed, "The diff could not be read"),
    };
    About { state, title: title.to_owned(), text: failure.to_string(), details: failure.details.clone(), notes: Vec::new() }
}

fn mode_words(modes: (Option<u32>, Option<u32>)) -> Option<String> {
    let (Some(old), Some(new)) = modes else { return None };
    if old == new {
        return None;
    }
    let kind = |mode: u32| match mode & 0o170_000 {
        0o120_000 => "a link",
        0o160_000 => "a submodule",
        _ => "a file",
    };
    Some(if kind(old) != kind(new) {
        format!("It was {} and is {} now", kind(old), kind(new))
    } else if new & 0o111 != 0 && old & 0o111 == 0 {
        "It can be run as a program now".to_owned()
    } else if old & 0o111 != 0 && new & 0o111 == 0 {
        "It can't be run as a program any more".to_owned()
    } else {
        format!("Its mode was {old:o} and is {new:o} now")
    })
}

fn sizes(old: Option<u64>, new: Option<u64>) -> String {
    match (old, new) {
        (Some(old), Some(new)) => format!("It had {} and has {} now.", size(old), size(new)),
        (None, Some(new)) => format!("It is new and has {}.", size(new)),
        (Some(old), None) => format!("It had {} and is gone.", size(old)),
        (None, None) => String::new(),
    }
}

/// The sizes of the contents that Git LFS keeps, before and after, if this is a diff of the small files that stand for them. Both are short enough to
/// be one hunk.
fn large_file(hunks: &[Hunk]) -> Option<(Option<u64>, Option<u64>)> {
    let [hunk] = hunks else { return None };
    if hunk.lines.len() > 12 {
        return None;
    }
    // The size on one side; none if there is no file on it, and an error if it is an ordinary text.
    let side = |other: LineKind| -> Result<Option<u64>, ()> {
        let lines: Vec<&[u8]> = hunk.lines.iter().filter(|line| line.kind != other).map(|line| line.bytes.as_slice()).collect();
        let Some(first) = lines.first() else { return Ok(None) };
        if *first != b"version https://git-lfs.github.com/spec/v1" || !lines.iter().any(|line| line.starts_with(b"oid ")) {
            return Err(());
        }
        let size = lines.iter().find_map(|line| line.strip_prefix(b"size ")).ok_or(())?;
        std::str::from_utf8(size).ok().and_then(|size| size.parse().ok()).map(Some).ok_or(())
    };
    Some((side(LineKind::Added).ok()?, side(LineKind::Deleted).ok()?))
}

#[cfg(test)]
mod tests {
    use asya_for_git_model::{DiffLine, EndOfLine, LineNumbers, ObjectId, RepoPath};

    use super::*;

    fn file(name: &str, kind: ChangeKind, content: DiffContent) -> FileDiff {
        let mode = Some(0o100_644);
        FileDiff { path: RepoPath::new(name).unwrap(), from: None, kind, modes: (mode, mode), content }
    }

    fn text(lines: &[(LineKind, &str)]) -> DiffContent {
        let line = |&(kind, text): &(LineKind, &str)| DiffLine {
            kind,
            numbers: LineNumbers { old: Some(1), new: Some(1) },
            bytes: text.into(),
            end: EndOfLine::Lf,
        };
        let hunk = Hunk { old: (1, 1), new: (1, 1), heading: Vec::new(), lines: lines.iter().map(line).collect() };
        DiffContent::Text { hunks: if lines.is_empty() { Vec::new() } else { vec![hunk] }, long_lines: false }
    }

    #[test]
    fn sizes_are_for_people() {
        let sizes = [0, 1, 1023, 1024, 1536, 1024 * 1024 - 1, 1024 * 1024, 5 << 30, 5 << 40].map(size);
        assert_eq!(sizes, ["0 bytes", "1 byte", "1023 bytes", "1.0 KB", "1.5 KB", "1023.9 KB", "1.0 MB", "5.0 GB", "5120.0 GB"]);
    }

    #[test]
    fn text_has_rows_and_everything_else_has_words() {
        let changed = text(&[(LineKind::Added, "a")]);
        assert_eq!(of_file(&file("a", ChangeKind::Modified, changed.clone()), false).state, State::Text);
        assert_eq!(of_file(&file("a", ChangeKind::Modified, changed), true).notes.len(), 1);
        let title = |kind, content, is_hiding| of_file(&file("a", kind, content), is_hiding).title;
        assert_eq!(title(ChangeKind::Added, text(&[]), false), "This file is empty");
        assert_eq!(title(ChangeKind::Modified, text(&[]), true), "Only whitespace changed");
        assert_eq!(title(ChangeKind::Renamed, DiffContent::Same, true), "The text is the same");
        assert_eq!(title(ChangeKind::Modified, DiffContent::NotShown(NotShown::TooLarge(9)), false), "This diff is too large to show");
        let large = of_file(&file("a", ChangeKind::Modified, DiffContent::NotShown(NotShown::Large(2048))), false);
        assert_eq!((large.state, large.text.as_str()), (State::Large, "It has 2.0 KB. Showing it can take a moment."));
    }

    #[test]
    fn a_picture_is_known_by_its_name() {
        let binary = || DiffContent::Binary { old: None, new: Some(10) };
        assert_eq!(of_file(&file("sail.PNG", ChangeKind::Added, binary()), false).state, State::Picture);
        let other = of_file(&file("sail.bin", ChangeKind::Added, binary()), false);
        assert_eq!((other.state, other.text.as_str()), (State::Words, "It is new and has 10 bytes."));
    }

    #[test]
    fn names_modes_and_submodules_are_told() {
        let mut moved = file("b", ChangeKind::Renamed, DiffContent::Same);
        moved.from = Some(RepoPath::new("a").unwrap());
        moved.modes = (Some(0o100_644), Some(0o100_755));
        assert_eq!(of_file(&moved, false).notes, ["Renamed from a", "It can be run as a program now"]);
        assert_eq!(mode_words((Some(0o100_644), Some(0o120_000))).unwrap(), "It was a file and is a link now");
        assert_eq!(mode_words((None, Some(0o100_644))), None);
        let id = |digit: &str| ObjectId::parse(&digit.repeat(40)).ok();
        let of = |old, new| of_file(&file("sub", ChangeKind::Modified, DiffContent::Submodule { old, new }), false).text;
        assert_eq!(of(id("a"), id("b")), "Its commit was aaaaaaa and is bbbbbbb now.");
        assert_eq!(of(id("a"), id("a")), "There are changes in it that are not committed there.");
    }

    #[test]
    fn a_file_of_lfs_tells_its_real_size() {
        const FIRST: &str = "version https://git-lfs.github.com/spec/v1";
        let changed = text(&[
            (LineKind::Context, FIRST),
            (LineKind::Deleted, "oid sha256:1"),
            (LineKind::Deleted, "size 2048"),
            (LineKind::Added, "oid sha256:2"),
            (LineKind::Added, "size 1024"),
        ]);
        let about = of_file(&file("sail.psd", ChangeKind::Modified, changed), false);
        assert_eq!((about.title.as_str(), about.text.as_str()), ("Kept with Git LFS", "It had 2.0 KB and has 1.0 KB now."));
        let new = text(&[(LineKind::Added, FIRST), (LineKind::Added, "oid sha256:2"), (LineKind::Added, "size 1024")]);
        assert_eq!(of_file(&file("sail.psd", ChangeKind::Added, new), false).text, "It is new and has 1.0 KB.");
        let odd = text(&[(LineKind::Added, FIRST), (LineKind::Added, "size many")]);
        assert_eq!(of_file(&file("sail.psd", ChangeKind::Added, odd), false).state, State::Text);
    }

    #[test]
    fn a_failure_keeps_its_details() {
        let about = failed(&Failure::with_details(FailureKind::ContentMissing, "missing blob"));
        assert_eq!((about.state, about.details.as_str()), (State::Missing, "missing blob"));
        assert!(about.title.contains("not here yet"));
        assert_eq!(failed(&Failure::new(FailureKind::Offline)).state, State::Failed);
    }
}
