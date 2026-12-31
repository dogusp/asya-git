use asya_for_git_model::{DiffLine, NotShown};
use proptest::prelude::*;

use super::*;
use crate::{Limits, parse};

type Line = (Vec<u8>, EndOfLine);

fn split(text: &[u8]) -> Vec<Line> {
    text.split_inclusive(|&byte| byte == b'\n')
        .map(|line| match line {
            [bytes @ .., b'\r', b'\n'] => (bytes.to_vec(), EndOfLine::CrLf),
            [bytes @ .., b'\n'] => (bytes.to_vec(), EndOfLine::Lf),
            bytes => (bytes.to_vec(), EndOfLine::None),
        })
        .collect()
}

/// Applies a patch as strictly as it can be done: every number and every line has to fit.
fn apply(patch: &[u8], text: &[u8]) -> Vec<u8> {
    let files = parse(patch, &Limits::default()).unwrap();
    let DiffContent::Text { hunks, .. } = &files[0].content else { panic!("no text") };
    let base = split(text);
    let mut out: Vec<Line> = Vec::new();
    let mut at = 0;
    for hunk in hunks {
        let first = hunk.old.0 as usize - usize::from(hunk.old.1 > 0);
        out.extend_from_slice(&base[at..first]);
        at = first;
        assert_eq!(
            hunk.new.0 as usize - usize::from(hunk.new.1 > 0),
            out.len(),
            "the hunk starts elsewhere: {}",
            String::from_utf8_lossy(patch)
        );
        for line in &hunk.lines {
            let content = (line.bytes.clone(), line.end);
            if line.kind != LineKind::Added {
                assert_eq!(base[at], content);
                at += 1;
            }
            if line.kind != LineKind::Deleted {
                out.push(content);
            }
        }
    }
    out.extend_from_slice(&base[at..]);
    assert!(out.iter().rev().skip(1).all(|line| line.1 != EndOfLine::None), "two lines became one");
    let mut bytes = Vec::new();
    for (line, end) in out {
        bytes.extend(line);
        bytes.extend_from_slice(match end {
            EndOfLine::Lf => b"\n",
            EndOfLine::CrLf => b"\r\n",
            EndOfLine::None => b"",
        });
    }
    bytes
}

/// A diff of two texts with one line of context, by the longest common part.
fn diff(old: &[u8], new: &[u8]) -> FileDiff {
    let (old, new) = (split(old), split(new));
    let mut common = vec![vec![0_usize; new.len() + 1]; old.len() + 1];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            common[i][j] = if old[i] == new[j] { common[i + 1][j + 1] + 1 } else { common[i + 1][j].max(common[i][j + 1]) };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut lines = Vec::new();
    while i < old.len() || j < new.len() {
        let (kind, line) = if i < old.len() && j < new.len() && old[i] == new[j] {
            (LineKind::Context, &old[i])
        } else if i < old.len() && (j == new.len() || common[i + 1][j] >= common[i][j + 1]) {
            (LineKind::Deleted, &old[i])
        } else {
            (LineKind::Added, &new[j])
        };
        let number = |at: usize| Some(u32::try_from(at + 1).unwrap());
        let numbers = asya_for_git_model::LineNumbers {
            old: if kind == LineKind::Added { None } else { number(i) },
            new: if kind == LineKind::Deleted { None } else { number(j) },
        };
        i += usize::from(kind != LineKind::Added);
        j += usize::from(kind != LineKind::Deleted);
        lines.push(((i, j), DiffLine { kind, numbers, bytes: line.0.clone(), end: line.1 }));
    }
    let near = |at: usize| (at.saturating_sub(1)..(at + 2).min(lines.len())).any(|other| lines[other].1.kind != LineKind::Context);
    let mut hunks: Vec<Hunk> = Vec::new();
    let mut open = false;
    for (at, ((old_end, new_end), line)) in lines.iter().enumerate() {
        if !near(at) {
            open = false;
            continue;
        }
        if !open {
            // Where the hunk starts: the lines before this one on both sides.
            let old_start = old_end - usize::from(line.kind != LineKind::Added);
            let new_start = new_end - usize::from(line.kind != LineKind::Deleted);
            let start = |at: usize| (u32::try_from(at).unwrap(), 0);
            hunks.push(Hunk { old: start(old_start), new: start(new_start), heading: Vec::new(), lines: Vec::new() });
            open = true;
        }
        let hunk = hunks.last_mut().unwrap();
        hunk.old.1 += u32::from(line.kind != LineKind::Added);
        hunk.new.1 += u32::from(line.kind != LineKind::Deleted);
        hunk.lines.push(line.clone());
    }
    for hunk in &mut hunks {
        hunk.old.0 += u32::from(hunk.old.1 > 0);
        hunk.new.0 += u32::from(hunk.new.1 > 0);
    }
    file(ChangeKind::Modified, hunks)
}

fn file(kind: ChangeKind, hunks: Vec<Hunk>) -> FileDiff {
    FileDiff {
        path: RepoPath::new("n").unwrap(),
        from: None,
        kind,
        modes: (None, None),
        content: DiffContent::Text { hunks, long_lines: false },
    }
}

fn hunks(file: &FileDiff) -> &[Hunk] {
    let DiffContent::Text { hunks, .. } = &file.content else { panic!("no text") };
    hunks
}

/// Chooses the changed lines this says yes to, counted through the whole diff.
fn choose(file: &FileDiff, mut yes: impl FnMut(usize) -> bool) -> Chosen {
    let mut count = 0;
    Chosen::Lines(
        hunks(file)
            .iter()
            .map(|hunk| {
                let changed = hunk.lines.iter().enumerate().filter(|(_, line)| line.kind != LineKind::Context);
                changed
                    .filter(|_| {
                        count += 1;
                        yes(count - 1)
                    })
                    .map(|(index, _)| index)
                    .collect()
            })
            .collect(),
    )
}

fn text(patch: Option<Vec<u8>>) -> String {
    String::from_utf8(patch.unwrap()).unwrap()
}

#[test]
fn some_lines_are_staged() {
    let file = diff(b"a\nb\nc\nd\n", b"a\nB\nX\nc\nd\n");
    // -b +B +X
    let patch = stage_patch(&file, &choose(&file, |line| line == 2)).unwrap();
    assert_eq!(text(patch), "diff --git a/n b/n\n--- a/n\n+++ b/n\n@@ -1,3 +1,4 @@\n a\n b\n+X\n c\n");
}

#[test]
fn some_lines_are_discarded() {
    let file = diff(b"a\nb\nc\nd\n", b"a\nB\nX\nc\nd\n");
    let patch = discard_patch(&file, &choose(&file, |line| line == 2)).unwrap();
    assert_eq!(text(patch), "diff --git a/n b/n\n--- a/n\n+++ b/n\n@@ -1,4 +1,3 @@\n a\n B\n-X\n c\n");
}

#[test]
fn later_hunks_have_the_right_numbers() {
    let old = b"1\n2\n3\n4\n5\n6\n7\n8\n";
    let file = diff(old, b"1\nx\ny\n2\n3\n4\n5\n6\nz\n8\n");
    assert_eq!(hunks(&file).len(), 2);
    let only_last = stage_patch(&file, &choose(&file, |line| line > 1)).unwrap().unwrap();
    assert!(String::from_utf8_lossy(&only_last).contains("@@ -6,3 +6,3 @@"));
    let one_and_last = stage_patch(&file, &choose(&file, |line| line != 0)).unwrap().unwrap();
    assert!(String::from_utf8_lossy(&one_and_last).contains("@@ -6,3 +7,3 @@"));
    assert_eq!(apply(&one_and_last, old), b"1\ny\n2\n3\n4\n5\n6\nz\n8\n");
}

#[test]
fn a_last_line_that_is_not_last_any_more_gets_a_newline() {
    for (old, new, line, expected) in [
        (&b"a\nc"[..], &b"a\nC"[..], 1, &b"a\nc\nC"[..]),
        (b"a\r\nc", b"a\r\nC", 1, b"a\r\nc\r\nC"),
        (b"c", b"C", 1, b"c\nC"),
        (b"c\n", b"c", 1, b"c\nc"),
        (b"c", b"c\n", 1, b"c\nc\n"),
        (b"a\nc", b"a\nC", 0, b"a\n"),
    ] {
        let file = diff(old, new);
        let patch = stage_patch(&file, &choose(&file, |at| at == line)).unwrap().unwrap();
        assert_eq!(apply(&patch, old), expected, "{}", String::from_utf8_lossy(&patch));
    }
    // The old last line comes back above the new one.
    let file = diff(b"a\nc", b"a\nC");
    let patch = discard_patch(&file, &choose(&file, |at| at == 0)).unwrap().unwrap();
    assert_eq!(apply(&patch, b"a\nC"), b"a\nc\nC");
}

#[test]
fn a_new_file() {
    let mut file = diff(b"", b"a\nb\n");
    file.kind = ChangeKind::Added;
    file.modes = (None, Some(0o100_755));
    let part = choose(&file, |line| line == 1);
    assert_eq!(
        text(stage_patch(&file, &part).unwrap()),
        "diff --git a/n b/n\nnew file mode 100755\n--- /dev/null\n+++ b/n\n@@ -0,0 +1,1 @@\n+b\n"
    );
    assert_eq!(text(discard_patch(&file, &part).unwrap()), "diff --git a/n b/n\n--- a/n\n+++ b/n\n@@ -1,2 +1,1 @@\n a\n-b\n");
    let whole = "diff --git a/n b/n\ndeleted file mode 100755\n--- a/n\n+++ /dev/null\n@@ -1,2 +0,0 @@\n-a\n-b\n";
    assert_eq!(text(discard_patch(&file, &Chosen::All).unwrap()), whole);
    assert_eq!(text(discard_patch(&file, &choose(&file, |_| true)).unwrap()), whole);
}

#[test]
fn a_deleted_file() {
    let mut file = diff(b"a\nb\n", b"");
    file.kind = ChangeKind::Deleted;
    file.modes = (Some(0o100_644), None);
    let part = choose(&file, |line| line == 0);
    assert_eq!(text(stage_patch(&file, &part).unwrap()), "diff --git a/n b/n\n--- a/n\n+++ b/n\n@@ -1,2 +1,1 @@\n-a\n b\n");
    assert_eq!(
        text(discard_patch(&file, &part).unwrap()),
        "diff --git a/n b/n\nnew file mode 100644\n--- /dev/null\n+++ b/n\n@@ -0,0 +1,1 @@\n+a\n"
    );
    assert_eq!(
        text(stage_patch(&file, &Chosen::All).unwrap()),
        "diff --git a/n b/n\ndeleted file mode 100644\n--- a/n\n+++ /dev/null\n@@ -1,2 +0,0 @@\n-a\n-b\n"
    );
}

#[test]
fn an_empty_file() {
    let mut file = file(ChangeKind::Added, Vec::new());
    file.modes = (None, Some(0o100_644));
    assert_eq!(text(stage_patch(&file, &Chosen::All).unwrap()), "diff --git a/n b/n\nnew file mode 100644\n");
    assert_eq!(text(discard_patch(&file, &Chosen::All).unwrap()), "diff --git a/n b/n\ndeleted file mode 100644\n");
    assert_eq!(stage_patch(&file, &Chosen::Lines(Vec::new())), Ok(None));
}

#[test]
fn a_renamed_file() {
    let mut file = diff(b"a\nb\n", b"a\nB\n");
    file.kind = ChangeKind::Renamed;
    file.from = Some(RepoPath::new("o ld").unwrap());
    file.path = RepoPath::new("n\u{fc}").unwrap();
    file.modes = (Some(0o100_644), Some(0o100_755));
    let part = choose(&file, |line| line == 1);
    assert_eq!(
        text(stage_patch(&file, &part).unwrap()),
        "diff --git a/o ld \"b/n\\303\\274\"\nold mode 100644\nnew mode 100755\nrename from o ld\nrename to \"n\\303\\274\"\n--- a/o ld\t\n+++ \"b/n\\303\\274\"\n\
         @@ -1,2 +1,3 @@\n a\n b\n+B\n"
    );
    // By lines the name and the mode stay, as a whole they go back.
    let back = text(discard_patch(&file, &choose(&file, |_| true)).unwrap());
    assert!(
        !back.contains("rename") && !back.contains("mode") && back.contains("--- \"a/n\\303\\274\"\n+++ \"b/n\\303\\274\"\n"),
        "{back}"
    );
    let back = text(discard_patch(&file, &Chosen::All).unwrap());
    assert!(back.contains("old mode 100755\nnew mode 100644\nrename from \"n\\303\\274\"\nrename to o ld\n"), "{back}");
}

#[test]
fn a_copy_and_a_mode() {
    let mut file = file(ChangeKind::Copied, Vec::new());
    file.content = DiffContent::Same;
    file.from = Some(RepoPath::new("o").unwrap());
    assert_eq!(text(stage_patch(&file, &Chosen::All).unwrap()), "diff --git a/o b/n\ncopy from o\ncopy to n\n");
    assert_eq!(discard_patch(&file, &Chosen::All), Err(PatchError::WholeOnly));
    file.kind = ChangeKind::Modified;
    file.from = None;
    file.modes = (Some(0o100_644), Some(0o100_755));
    assert_eq!(text(discard_patch(&file, &Chosen::All).unwrap()), "diff --git a/n b/n\nold mode 100755\nnew mode 100644\n");
    assert_eq!(stage_patch(&file, &Chosen::Nothing), Ok(None));
}

#[test]
fn another_type_goes_as_a_whole() {
    let mut file = diff(b"a\nb\n", b"");
    file.kind = ChangeKind::TypeChanged;
    file.modes = (Some(0o100_644), None);
    assert_eq!(stage_patch(&file, &choose(&file, |line| line == 0)), Err(PatchError::WholeOnly));
    assert!(text(stage_patch(&file, &Chosen::All).unwrap()).contains("deleted file mode 100644\n--- a/n\n+++ /dev/null\n"));
    assert!(text(discard_patch(&file, &Chosen::All).unwrap()).contains("new file mode 100644\n--- /dev/null\n+++ b/n\n"));
}

#[test]
fn a_link_goes_as_a_whole() {
    let link = Some(0o120_000);
    let mut file = diff(b"a", b"b");
    file.modes = (link, link);
    for lines in [&[0][..], &[1]] {
        let part = choose(&file, |line| lines.contains(&line));
        assert_eq!(stage_patch(&file, &part), Err(PatchError::WholeOnly));
        assert_eq!(discard_patch(&file, &part), Err(PatchError::WholeOnly));
    }
    assert_eq!(stage_patch(&file, &choose(&file, |_| false)), Ok(None));
    assert_eq!(stage_patch(&file, &Chosen::Nothing), Ok(None));
    for whole in [Chosen::All, choose(&file, |_| true)] {
        assert_eq!(apply(&stage_patch(&file, &whole).unwrap().unwrap(), b"a"), b"b");
        assert_eq!(apply(&discard_patch(&file, &whole).unwrap().unwrap(), b"b"), b"a");
    }
}

#[test]
fn modes_that_did_not_change_are_not_written() {
    let mut file = diff(b"a\n", b"b\n");
    file.modes = (Some(0o100_644), Some(0o100_644));
    for patch in [stage_patch(&file, &Chosen::All), discard_patch(&file, &Chosen::All)] {
        assert!(!text(patch.unwrap()).contains("mode"));
    }
    file.content = DiffContent::Same;
    assert_eq!(stage_patch(&file, &Chosen::All), Ok(None));
}

/// A hunk with these ranges whose only line is this change.
fn bare(old: (u32, u32), new: (u32, u32), kind: LineKind) -> FileDiff {
    let numbers = asya_for_git_model::LineNumbers { old: (old.1 > 0).then_some(old.0), new: (new.1 > 0).then_some(new.0) };
    let line = DiffLine { kind, numbers, bytes: b"x".to_vec(), end: EndOfLine::Lf };
    file(ChangeKind::Modified, vec![Hunk { old, new, heading: Vec::new(), lines: vec![line] }])
}

#[test]
fn a_diff_without_context_is_refused() {
    for file in [
        bare((2, 0), (3, 1), LineKind::Added),
        bare((1, 0), (2, 1), LineKind::Added),
        bare((5, 1), (4, 0), LineKind::Deleted),
        bare((2, 1), (1, 0), LineKind::Deleted),
        // Only the new side tells that something stands before it.
        bare((1, 1), (1, 0), LineKind::Deleted),
    ] {
        assert_eq!(stage_patch(&file, &Chosen::All), Err(PatchError::NoContext), "{file:?}");
        assert_eq!(discard_patch(&file, &choose(&file, |_| true)), Err(PatchError::NoContext), "{file:?}");
        assert_eq!(stage_patch(&file, &Chosen::Nothing), Ok(None));
    }
}

#[test]
fn changes_at_the_start_of_a_file_are_good() {
    for (old, new) in [
        (&b"a\nb\n"[..], &b"x\na\nb\n"[..]),
        (b"a\nb\n", b"b\n"),
        (b"a\n", b"x\n"),
        (b"", b"a\n"),
        (b"a\n", b""),
        (b"a\nb\n", b"a\nx\nb\n"),
    ] {
        let file = diff(old, new);
        assert_eq!(apply(&stage_patch(&file, &Chosen::All).unwrap().unwrap(), old), new);
        assert_eq!(apply(&discard_patch(&file, &Chosen::All).unwrap().unwrap(), new), old);
    }
}

#[test]
fn what_has_no_lines_is_refused() {
    let mut file = diff(b"a\n", b"b\n");
    file.kind = ChangeKind::Conflicted;
    assert_eq!(stage_patch(&file, &Chosen::All), Err(PatchError::NoLines));
    file.kind = ChangeKind::Modified;
    for content in [
        DiffContent::Binary { old: None, new: None },
        DiffContent::Submodule { old: None, new: None },
        DiffContent::NotShown(NotShown::Large(1)),
    ] {
        file.content = content;
        assert_eq!(stage_patch(&file, &Chosen::All), Err(PatchError::NoLines));
        assert_eq!(discard_patch(&file, &Chosen::All), Err(PatchError::NoLines));
    }
}

#[test]
fn a_choice_for_another_diff_is_refused() {
    let file = diff(b"a\nb\n", b"a\nc\n");
    for lines in [vec![], vec![vec![0]], vec![vec![3]], vec![vec![1], vec![1]]] {
        assert_eq!(stage_patch(&file, &Chosen::Lines(lines.clone())), Err(PatchError::OtherDiff), "{lines:?}");
    }
}

/// Texts of few different lines, so that two of them have much in common; with and without a last newline.
fn any_text() -> impl Strategy<Value = Vec<u8>> {
    let line = proptest::sample::select(vec!["a", "b", "c", "", "-- a", "++ b", "@@ -1 +1 @@", "\\ No"]);
    let end = prop_oneof![4 => Just("\n"), 1 => Just("\r\n")];
    (proptest::collection::vec((line, end), 0..14), any::<bool>()).prop_map(|(lines, open)| {
        let mut text: String = lines.iter().flat_map(|(line, end)| [*line, *end]).collect();
        if open {
            text.truncate(text.trim_end_matches(['\n', '\r']).len());
        }
        text.into_bytes()
    })
}

fn all_newlines(text: &[u8]) -> bool {
    text.is_empty() || text.ends_with(b"\n")
}

proptest! {
    #[test]
    fn all_of_it_makes_the_other_file(old in any_text(), new in any_text()) {
        let file = diff(&old, &new);
        if let Some(patch) = stage_patch(&file, &choose(&file, |_| true)).unwrap() {
            prop_assert_eq!(apply(&patch, &old), new.clone());
            prop_assert_eq!(stage_patch(&file, &Chosen::All).unwrap(), Some(patch));
        }
        if let Some(patch) = discard_patch(&file, &Chosen::All).unwrap() {
            prop_assert_eq!(apply(&patch, &new), old);
        }
    }

    #[test]
    fn chosen_and_rest_make_the_whole(old in any_text(), new in any_text(), choice in proptest::collection::vec(any::<bool>(), 28)) {
        let file = diff(&old, &new);
        let chosen = choose(&file, |line| choice[line]);
        let rest = choose(&file, |line| !choice[line]);
        let staged = stage_patch(&file, &chosen).unwrap().map_or(old.clone(), |patch| apply(&patch, &old));
        // Staging some lines gives what discarding the others gives.
        let kept = discard_patch(&file, &rest).unwrap().map_or(new.clone(), |patch| apply(&patch, &new));
        if all_newlines(&old) && all_newlines(&new) {
            prop_assert_eq!(&staged, &kept);
        }
        // What is left goes in afterwards, and the file is the new one.
        let left = diff(&staged, &new);
        let whole = stage_patch(&left, &Chosen::All).unwrap().filter(|_| staged != new).map_or(staged.clone(), |patch| apply(&patch, &staged));
        prop_assert_eq!(whole, new);
    }

    #[test]
    fn a_written_patch_is_read_as_the_same(old in any_text(), new in any_text()) {
        let file = diff(&old, &new);
        if old != new {
            let patch = stage_patch(&file, &Chosen::All).unwrap().unwrap();
            prop_assert_eq!(parse(&patch, &Limits::default()).unwrap(), vec![file]);
        }
    }
}
