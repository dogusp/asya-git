use std::fmt::Write as _;

use proptest::prelude::*;

use super::*;

const ID: &str = "7c41e9a0b1c2d3e4f5061728394a5b6c7d8e9f00";
const OTHER: &str = "0a5043e59fa24f63b9c638a74fa18639e0558d69";
const ZERO: &str = "0000000000000000000000000000000000000000";

fn read(text: &str) -> Vec<FileDiff> {
    parse(text.as_bytes(), &Limits::default()).unwrap()
}

fn one(text: &str) -> FileDiff {
    let mut files = read(text);
    assert_eq!(files.len(), 1);
    files.remove(0)
}

fn fails(text: &str) -> ParseErrorKind {
    parse(text.as_bytes(), &Limits::default()).unwrap_err().kind
}

fn hunks(file: &FileDiff) -> &[Hunk] {
    match &file.content {
        DiffContent::Text { hunks, .. } => hunks,
        other => panic!("no text: {other:?}"),
    }
}

/// Each line as its sign, its text and its end.
fn lines(hunk: &Hunk) -> Vec<String> {
    hunk.lines
        .iter()
        .map(|line| {
            let sign = match line.kind {
                LineKind::Context => ' ',
                LineKind::Added => '+',
                LineKind::Deleted => '-',
            };
            let end = match line.end {
                EndOfLine::Lf => "",
                EndOfLine::CrLf => "\\r",
                EndOfLine::None => "\\0",
            };
            format!("{sign}{}{end}", String::from_utf8_lossy(&line.bytes))
        })
        .collect()
}

#[test]
fn nothing_is_nothing() {
    assert_eq!(read(""), Vec::new());
}

#[test]
fn a_changed_file() {
    let file = one(&format!(
        "diff --git a/n b/n\nindex {ID}..{OTHER} 100644\n--- a/n\n+++ b/n\n@@ -1,3 +1,3 @@ fn main() {{\n a\n-b\n-c\n\\ No newline at end of file\n+C\r\n+\n"
    ));
    assert_eq!((file.path.as_bytes(), file.kind, file.modes), (&b"n"[..], ChangeKind::Modified, (Some(0o100_644), Some(0o100_644))));
    let [hunk] = hunks(&file) else { panic!() };
    assert_eq!((hunk.old, hunk.new, &hunk.heading[..]), ((1, 3), (1, 3), &b"fn main() {"[..]));
    assert_eq!(lines(hunk), [" a", "-b", "-c\\0", "+C\\r", "+"]);
    let numbers: Vec<_> = hunk.lines.iter().map(|line| (line.numbers.old, line.numbers.new)).collect();
    assert_eq!(numbers, [(Some(1), Some(1)), (Some(2), None), (Some(3), None), (None, Some(2)), (None, Some(3))]);
}

#[test]
fn a_return_without_a_newline_belongs_to_the_line() {
    let file = one(&format!(
        "diff --git a/n b/n\nindex {ID}..{OTHER} 100644\n--- a/n\n+++ b/n\n@@ -1 +1 @@\n-a\r\n+a\r\n\\ No newline at end of file\n"
    ));
    let line = &hunks(&file)[0].lines;
    assert_eq!((&line[0].bytes[..], line[0].end), (&b"a"[..], EndOfLine::CrLf));
    assert_eq!((&line[1].bytes[..], line[1].end), (&b"a\r"[..], EndOfLine::None));
}

#[test]
fn lines_that_look_like_headers_stay_lines() {
    let file = one(&format!(
        "diff --git a/n b/n\nindex {ID}..{OTHER} 100644\n--- a/n\n+++ b/n\n@@ -1,2 +1,2 @@\n--- a/x\n-@ -1 +1 @@\n+++ b/x\n+diff --git a/y b/y\n"
    ));
    assert_eq!(lines(&hunks(&file)[0]), ["--- a/x", "-@ -1 +1 @@", "+++ b/x", "+diff --git a/y b/y"]);
}

#[test]
fn an_empty_line_without_its_sign() {
    let file = one(&format!("diff --git a/n b/n\nindex {ID}..{OTHER} 100644\n--- a/n\n+++ b/n\n@@ -1,3 +1,2 @@\n a\n\n-b\n"));
    assert_eq!(lines(&hunks(&file)[0]), [" a", " ", "-b"]);
}

#[test]
fn names() {
    let file = one(&format!(
        "diff --git \"a/ta\\tb x\" \"b/ta\\tb x\"\nindex {ID}..{OTHER} 100644\n--- \"a/ta\\tb x\"\t\n+++ \"b/ta\\tb x\"\t\n@@ -1 +1 @@\n-q\n+r\n"
    ));
    assert_eq!(file.path.as_bytes(), b"ta\tb x");
    let file = one("diff --git a/a b b/a b\nold mode 100755\nnew mode 100644\n");
    assert_eq!(file.path.as_bytes(), b"a b");
    assert_eq!((file.modes, file.content), ((Some(0o100_755), Some(0o100_644)), DiffContent::Same));
}

#[test]
fn renamed_and_copied() {
    let file = one("diff --git a/ren b/ren amed\nsimilarity index 100%\nrename from ren\nrename to ren amed\n");
    assert_eq!((file.kind, file.path.as_bytes(), file.content), (ChangeKind::Renamed, &b"ren amed"[..], DiffContent::Same));
    assert_eq!(file.from.unwrap().as_bytes(), b"ren");
    let file = one(&format!(
        "diff --git a/c1 b/c2\nsimilarity index 90%\ncopy from c1\ncopy to c2\nindex {ID}..{OTHER} 100644\n--- a/c1\n+++ b/c2\n@@ -3 +3,2 @@ 2\n 9\n+z\n"
    ));
    assert_eq!((file.kind, file.path.as_bytes()), (ChangeKind::Copied, &b"c2"[..]));
    assert_eq!(hunks(&file).len(), 1);
}

#[test]
fn new_and_deleted() {
    let files = read(&format!(
        "diff --git a/e b/e\nnew file mode 100644\nindex {ZERO}..{ID}\ndiff --git a/n b/n\nnew file mode 100755\nindex {ZERO}..{ID}\n--- /dev/null\n+++ b/n\n\
         @@ -0,0 +1 @@\n+x\ndiff --git a/g b/g\ndeleted file mode 100644\nindex {ID}..{ZERO}\n--- a/g\n+++ /dev/null\n@@ -1 +0,0 @@\n-x\n"
    ));
    let kinds: Vec<_> = files.iter().map(|file| (file.path.as_bytes(), file.kind, file.modes, hunks(file).len())).collect();
    assert_eq!(
        kinds,
        [
            (&b"e"[..], ChangeKind::Added, (None, Some(0o100_644)), 0),
            (b"n", ChangeKind::Added, (None, Some(0o100_755)), 1),
            (b"g", ChangeKind::Deleted, (Some(0o100_644), None), 1),
        ]
    );
}

#[test]
fn another_type_is_two_parts() {
    let files = read(&format!(
        "diff --git a/l b/l\ndeleted file mode 100644\nindex {ID}..{ZERO}\n--- a/l\n+++ /dev/null\n@@ -1 +0,0 @@\n-l\ndiff --git a/l b/l\nnew file mode 120000\n\
         index {ZERO}..{OTHER}\n--- /dev/null\n+++ b/l\n@@ -0,0 +1 @@\n+t\n\\ No newline at end of file\n"
    ));
    assert_eq!(files.len(), 2);
    assert!(files.iter().all(|file| file.kind == ChangeKind::TypeChanged));
    assert_eq!((files[0].modes, files[1].modes), ((Some(0o100_644), None), (None, Some(0o120_000))));
}

#[test]
fn binary() {
    let file = one(&format!("diff --git a/b b/b\nindex {ID}..{OTHER} 100644\nBinary files a/b and b/b differ\n"));
    assert_eq!(file.content, DiffContent::Binary { old: None, new: None });
    let patch = "GIT binary patch\nliteral 5\nMcmYew%wtFb00ln*oB#j-\n\nliteral 7\nliteral\n\n";
    let files = read(&format!(
        "diff --git a/b b/b\nindex {ID}..{OTHER} 100644\n{patch}diff --git a/c b/c\nnew file mode 100644\nindex {ZERO}..{OTHER}\n{patch}"
    ));
    assert_eq!(files[0].content, DiffContent::Binary { old: Some(7), new: Some(5) });
    assert_eq!(files[1].content, DiffContent::Binary { old: None, new: Some(5) });
    let file = one("diff --git a/b b/b\nGIT binary patch\ndelta 5\nMcmYew%wtFb00ln*oB#j-\n\ndelta 9\nxx\n\n");
    assert_eq!(file.content, DiffContent::Binary { old: None, new: None });
}

#[test]
fn submodules() {
    let id = |text| Some(ObjectId::parse(text).unwrap());
    let changed = format!(
        "diff --git a/s b/s\nindex {ID}..{OTHER} 160000\n--- a/s\n+++ b/s\n@@ -1 +1 @@\n-Subproject commit {ID}\n+Subproject commit {OTHER}\n"
    );
    assert_eq!(one(&changed).content, DiffContent::Submodule { old: id(ID), new: id(OTHER) });
    let dirty = format!("diff --git a/s b/s\n--- a/s\n+++ b/s\n@@ -1 +1 @@\n-Subproject commit {ID}\n+Subproject commit {ID}-dirty\n");
    assert_eq!(one(&dirty).content, DiffContent::Submodule { old: id(ID), new: id(ID) });
    assert_eq!(one(&dirty).modes, (Some(0o160_000), Some(0o160_000)));
    assert_eq!(one(&changed).modes, (Some(0o160_000), Some(0o160_000)));
    let new = format!(
        "diff --git a/s b/s\nnew file mode 160000\nindex {ZERO}..{ID}\n--- /dev/null\n+++ b/s\n@@ -0,0 +1 @@\n+Subproject commit {ID}\n"
    );
    assert_eq!(one(&new).content, DiffContent::Submodule { old: None, new: id(ID) });
    // A file that only says the same words is a file.
    assert_eq!(hunks(&one(&changed.replace("160000", "100644"))).len(), 1);
}

#[test]
fn a_merge_is_read_against_its_first_parent() {
    let text = format!(
        "diff --cc f\nindex {ID},{OTHER}..{ZERO}\n--- a/f\n+++ b/f\n@@@ -1,3 -1,3 +1,7 @@@ here\n  a\n  \n++<<<<<<< HEAD\n +m\n++=======\n+ o\n++>>>>>>> o\n"
    );
    let file = one(&text);
    assert_eq!(file.kind, ChangeKind::Conflicted);
    let [hunk] = hunks(&file) else { panic!() };
    assert_eq!((hunk.old, hunk.new, &hunk.heading[..]), ((1, 3), (1, 7), &b"here"[..]));
    assert_eq!(lines(hunk), [" a", " ", "+<<<<<<< HEAD", " m", "+=======", "+o", "+>>>>>>> o"]);
    assert_eq!(hunk.lines[3].numbers, LineNumbers { old: Some(3), new: Some(4) });
    assert_eq!(one(&text.replace(ZERO, ID)).kind, ChangeKind::Modified);
}

#[test]
fn lines_of_other_parents_are_left_out() {
    let file = one(&format!(
        "diff --cc n\nindex {ID},{OTHER}..{ID}\n--- a/n\n+++ b/n\n@@@ -1,2 -1,2 +1,2 @@@\n  a\n- M\n -O\n++end\n@@@ -9,1 -9,2 +9,1 @@@\n  x\n -y\n"
    ));
    let [hunk] = hunks(&file) else { panic!("the second hunk has no change against the first parent") };
    assert_eq!(lines(hunk), [" a", "-M", "+end"]);
}

#[test]
fn a_merge_without_lines() {
    let file = one(&format!("diff --cc b\nindex {ID},{OTHER}..{ZERO}\nmode 100755,100644..100755\nBinary files differ\n"));
    assert_eq!((file.kind, file.modes), (ChangeKind::Conflicted, (Some(0o100_755), Some(0o100_755))));
    assert_eq!(file.content, DiffContent::Binary { old: None, new: None });
    let file = one(&format!("diff --cc d\nindex {ID},{OTHER}..{ZERO}\ndeleted file mode 100644,100644\n--- a/d\n+++ /dev/null\n"));
    assert_eq!((file.kind, file.modes, hunks(&file).len()), (ChangeKind::Deleted, (Some(0o100_644), None), 0));
}

#[test]
fn unmerged_files() {
    let files = read(&format!(
        "* Unmerged path n\ndiff --git a/n b/n\nindex {ID}..{OTHER} 100644\n--- a/n\n+++ b/n\n@@ -1 +1 @@\n-a\n+b\n* Unmerged path o\n"
    ));
    assert_eq!(files.len(), 2);
    assert!(files.iter().all(|file| file.kind == ChangeKind::Conflicted));
    assert_eq!(hunks(&files[0]).len(), 1);
    assert_eq!(files[1].content, DiffContent::Same);
}

#[test]
fn large_files_are_not_shown() {
    let text = format!(
        "diff --git a/n b/n\nindex {ID}..{OTHER} 100644\n--- a/n\n+++ b/n\n@@ -1 +1 @@\n-aaaa\n+b\ndiff --git a/m b/m\nold mode 100644\nnew mode 100755\n"
    );
    let with = |bytes_large, bytes_max, line_max| {
        parse(text.as_bytes(), &Limits { bytes_large, bytes_max, line_max, ..Limits::default() }).unwrap()
    };
    assert_eq!(with(21, 21, 4)[0].content.clone(), one(text.split("diff --git a/m").next().unwrap()).content);
    assert_eq!(with(20, 21, 4)[0].content, DiffContent::NotShown(NotShown::Large(21)));
    assert_eq!(with(5, 20, 4)[0].content, DiffContent::NotShown(NotShown::TooLarge(21)));
    assert_eq!(with(5, 20, 4)[1].kind, ChangeKind::Modified);
    assert!(matches!(with(21, 21, 3)[0].content, DiffContent::Text { long_lines: true, .. }));
}

#[test]
fn many_lines_are_not_shown() {
    let text = format!("diff --git a/n b/n\nindex {ID}..{OTHER} 100644\n--- a/n\n+++ b/n\n@@ -1,2 +1 @@\n a\n-b\n@@ -9 +8,2 @@\n c\n+d\n");
    let with = |lines_max| parse(text.as_bytes(), &Limits { lines_max, ..Limits::default() }).unwrap().remove(0);
    assert_eq!(hunks(&with(4)).len(), 2);
    let DiffContent::NotShown(NotShown::TooLarge(size)) = with(3).content else { panic!() };
    assert_eq!(size, text.len() as u64 - text.find("@@").unwrap() as u64);
    assert_eq!(with(3).modes, (Some(0o100_644), Some(0o100_644)));
}

#[test]
fn a_link_is_told_by_its_modes() {
    let file = one(&format!(
        "diff --git a/l b/l\nindex {ID}..{OTHER} 120000\n--- a/l\n+++ b/l\n@@ -1 +1 @@\n-a\n\\ No newline at end of file\n+b\n\\ No newline at end of file\n"
    ));
    assert_eq!((file.kind, file.modes), (ChangeKind::Modified, (Some(0o120_000), Some(0o120_000))));
    assert!(!file.has_lines_to_choose());
}

#[test]
fn modes_that_nobody_wrote_are_not_known() {
    assert_eq!(one("diff --git a/x b/y\nsimilarity index 100%\nrename from x\nrename to y\n").modes, (None, None));
}

/// Git writes this name without quotes, so what is in it can't be told from a diff. It never comes for the path that was asked for.
#[test]
fn a_name_can_forge_a_diff_but_only_of_another_path() {
    let name = "z\ndiff --git a/f b/f\nindex 1..2 100644\n--- a/f\n+++ b/f\n@@ -1 +1 @@\n-good\n+bad";
    let files = read(&format!("* Unmerged path {name}\n"));
    let paths: Vec<_> = files.iter().map(|file| file.path.as_bytes()).collect();
    assert_eq!(paths, [b"z", b"f"]);
    assert!(files.iter().all(|file| file.path.as_bytes() != name.as_bytes()), "so the caller drops both");
}

#[test]
fn what_is_no_diff_is_refused() {
    let start = "diff --git a/n b/n\n--- a/n\n+++ b/n\n";
    for (text, kind) in [
        ("commit 1\n".to_owned(), ParseErrorKind::Unexpected),
        ("diff --git a/n b/n".to_owned(), ParseErrorKind::CutOff),
        ("diff --git x x\n".to_owned(), ParseErrorKind::Name),
        ("diff --git a/../x b/../x\n".to_owned(), ParseErrorKind::Name),
        ("diff --git a/x b/y\nrename from x\n".to_owned(), ParseErrorKind::Name),
        ("diff --git a/n b/n\nold mode 1008\n".to_owned(), ParseErrorKind::Number),
        ("diff --git a/n b/n\nnew file mode 100644\ndeleted file mode 100644\n".to_owned(), ParseErrorKind::Unexpected),
        ("diff --git a/n b/n\n--- a/n\n".to_owned(), ParseErrorKind::Unexpected),
        ("diff --git a/n b/n\nGIT binary patch\nliteral 5\nabc\n".to_owned(), ParseErrorKind::CutOff),
        ("diff --git a/n b/n\nGIT binary patch\nliteral x\n\n".to_owned(), ParseErrorKind::Number),
        (format!("{start}@@ -1,2 +1 @@\n a\n"), ParseErrorKind::CutOff),
        (format!("{start}@@ -1,2 +1 @@\n a\n-b"), ParseErrorKind::CutOff),
        (format!("{start}@@ -1 +1 @@\n-a\n-b\n"), ParseErrorKind::Number),
        (format!("{start}@@ -1 +1 @@\nxa\n"), ParseErrorKind::Unexpected),
        (format!("{start}@@ -1,4294967295 +1 @@\n a\n"), ParseErrorKind::Number),
        (format!("{start}@@ -1,99999999999999999999 +1 @@\n a\n"), ParseErrorKind::Number),
        (format!("{start}@@ -0,1 +1 @@\n a\n"), ParseErrorKind::Number),
        (format!("{start}@@@ -1 -1 +1 @@@\n  a\n"), ParseErrorKind::Number),
    ] {
        assert_eq!(fails(&text), kind, "{text}");
    }
}

#[test]
fn an_error_says_where() {
    let error = parse(b"diff --git a/n b/n\nold mode 100644\nnew mode 1x\n", &Limits::default()).unwrap_err();
    assert_eq!(error, ParseError { at: 35, kind: ParseErrorKind::Number });
}

fn any_line() -> impl Strategy<Value = (LineKind, Vec<u8>, EndOfLine)> {
    let kind = prop_oneof![Just(LineKind::Context), Just(LineKind::Added), Just(LineKind::Deleted)];
    let byte = prop_oneof![4 => any::<u8>(), 1 => Just(b'-'), 1 => Just(b'@'), 1 => Just(b' ')];
    let bytes = proptest::collection::vec(byte, 0..12).prop_map(|mut bytes| {
        bytes.retain(|&byte| byte != b'\n');
        while bytes.last() == Some(&b'\r') {
            bytes.pop();
        }
        bytes
    });
    (kind, bytes, prop_oneof![Just(EndOfLine::Lf), Just(EndOfLine::CrLf)])
}

proptest! {
    #[test]
    fn every_line_comes_through(input in proptest::collection::vec(any_line(), 1..30), last_open in any::<bool>()) {
        let mut hunk = Hunk { old: (5, 0), new: (7, 0), heading: b"head".to_vec(), lines: Vec::new() };
        for (kind, bytes, end) in input {
            let mut numbers = LineNumbers { old: None, new: None };
            if kind != LineKind::Added {
                numbers.old = Some(5 + hunk.old.1);
                hunk.old.1 += 1;
            }
            if kind != LineKind::Deleted {
                numbers.new = Some(7 + hunk.new.1);
                hunk.new.1 += 1;
            }
            hunk.lines.push(DiffLine { kind, numbers, bytes, end });
        }
        if last_open {
            hunk.lines.last_mut().unwrap().end = EndOfLine::None;
        }
        let mut header = String::from("diff --git a/n b/n\nindex 0..0 100644\n--- a/n\n+++ b/n\n");
        writeln!(header, "@@ -{},{} +{},{} @@ head", hunk.old.0, hunk.old.1, hunk.new.0, hunk.new.1).unwrap();
        let mut patch = header.into_bytes();
        for line in &hunk.lines {
            patch.push(match line.kind { LineKind::Context => b' ', LineKind::Added => b'+', LineKind::Deleted => b'-' });
            patch.extend_from_slice(&line.bytes);
            patch.extend_from_slice(match line.end { EndOfLine::Lf => b"\n", EndOfLine::CrLf => b"\r\n", EndOfLine::None => b"\n\\ No newline\n" });
        }
        let files = parse(&patch, &Limits::default()).unwrap();
        prop_assert_eq!(hunks(&files[0]), &[hunk][..]);
    }

    #[test]
    fn noise_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..200)) {
        let _ = parse(&bytes, &Limits::default());
    }

    #[test]
    fn damaged_diffs_never_panic(
        pieces in proptest::collection::vec(proptest::sample::select(vec![
            "diff --git a/n b/n\n", "diff --cc n\n", "index 1,2..0000\n", "index 1..2 160000\n", "--- a/n\n", "+++ b/n\n", "--- /dev/null\n",
            "@@ -1 +1 @@\n", "@@ -1,2 +0,0 @@ x\n", "@@@ -1 -1 +1 @@@\n", "@@@@\n", "@@\n", "-a\n", "+a\n", " a\n", "\n", "  a\n", "- a\n", "\\ No newline\n",
            "rename from n\n", "rename to m\n", "copy to \"\\3\n", "new file mode 160000\n", "mode 1,2..3\n", "mode ..\n", "GIT binary patch\n",
            "literal 3\n", "Binary files differ\n", "* Unmerged path n\n", "Subproject commit x\n", "@",
        ]), 0..14),
    ) {
        let _ = parse(pieces.concat().as_bytes(), &Limits::default());
        let _ = parse(pieces.concat().as_bytes(), &Limits { bytes_large: 3, bytes_max: 9, lines_max: 2, line_max: 1 });
    }
}
