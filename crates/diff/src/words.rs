//! What changed inside a line that was replaced by another one.

use std::ops::Range;

use asya_for_git_model::{DiffLine, LineKind, Span};

/// In longer lines no words are looked for: whoever has such lines (minified code, data) doesn't read them.
const LINE_MAX: usize = 5_000;

/// The table that compares the words has at most so many fields. Beyond it, everything between the common start and end is marked.
const TABLE_MAX: usize = 250_000;

/// The pairs of lines that replaced each other, as places of the deleted and the added one: the first deleted line of a run with the first
/// added one after it, and so on.
#[must_use]
pub fn paired_lines(lines: &[DiffLine]) -> Vec<(usize, usize)> {
    let mut pairs = Vec::new();
    let mut at = 0;
    while at < lines.len() {
        let run = |from: usize, kind: LineKind| lines[from..].iter().take_while(|line| line.kind == kind).count();
        let deleted = run(at, LineKind::Deleted);
        let added = run(at + deleted, LineKind::Added);
        pairs.extend((0..deleted.min(added)).map(|index| (at + index, at + deleted + index)));
        at += (deleted + added).max(1);
    }
    pairs
}

/// What changed between two lines, as places in the bytes of each. Both are empty if the lines have so little in common that marks would say
/// nothing: then all of it changed.
#[must_use]
pub fn changed_words(old: &str, new: &str) -> (Vec<Span>, Vec<Span>) {
    if old == new || old.len() > LINE_MAX || new.len() > LINE_MAX {
        return (Vec::new(), Vec::new());
    }
    let (old_words, new_words) = (words(old), words(new));
    let same = |a: &Range<usize>, b: &Range<usize>| old[a.clone()] == new[b.clone()];

    let start = old_words.iter().zip(&new_words).take_while(|(a, b)| same(a, b)).count();
    let end = old_words[start..].iter().rev().zip(new_words[start..].iter().rev()).take_while(|(a, b)| same(a, b)).count();
    let old_middle = start..old_words.len() - end;
    let new_middle = start..new_words.len() - end;
    let mut old_changed = vec![false; old_words.len()];
    let mut new_changed = vec![false; new_words.len()];
    old_changed[old_middle.clone()].fill(true);
    new_changed[new_middle.clone()].fill(true);
    for (a, b) in common(&old_words[old_middle], &new_words[new_middle], same) {
        old_changed[start + a] = false;
        new_changed[start + b] = false;
    }

    let kept: usize = old_words
        .iter()
        .zip(&old_changed)
        .filter(|&(word, &changed)| !changed && !old[word.clone()].trim().is_empty())
        .map(|(word, _)| word.len())
        .sum();
    if kept * 4 < old.trim().len().max(new.trim().len()) {
        return (Vec::new(), Vec::new());
    }
    (spans(old, &old_words, &old_changed), spans(new, &new_words, &new_changed))
}

/// Words, stretches of white space, and every other character alone. Scripts that write no spaces between words are taken by character.
fn words(line: &str) -> Vec<Range<usize>> {
    #[derive(PartialEq, Clone, Copy)]
    enum Sort {
        Word,
        Space,
        Alone,
    }
    let mut words: Vec<Range<usize>> = Vec::new();
    let mut before = Sort::Alone;
    for (at, c) in line.char_indices() {
        let sort = if c.is_whitespace() {
            Sort::Space
        } else if c == '_' || (c.is_alphanumeric() && c < '\u{2e80}') {
            Sort::Word
        } else {
            Sort::Alone
        };
        let end = at + c.len_utf8();
        match words.last_mut() {
            Some(word) if sort == before && sort != Sort::Alone => word.end = end,
            _ => words.push(at..end),
        }
        before = sort;
    }
    words
}

/// The longest row of words both have in the same order, as pairs of places.
fn common(old: &[Range<usize>], new: &[Range<usize>], same: impl Fn(&Range<usize>, &Range<usize>) -> bool) -> Vec<(usize, usize)> {
    if old.is_empty() || new.is_empty() || (old.len() + 1) * (new.len() + 1) > TABLE_MAX {
        return Vec::new();
    }
    let width = new.len() + 1;
    let mut length = vec![0_u32; (old.len() + 1) * width];
    for a in (0..old.len()).rev() {
        for b in (0..new.len()).rev() {
            length[a * width + b] = if same(&old[a], &new[b]) {
                length[(a + 1) * width + b + 1] + 1
            } else {
                length[(a + 1) * width + b].max(length[a * width + b + 1])
            };
        }
    }
    let (mut a, mut b) = (0, 0);
    let mut pairs = Vec::new();
    while a < old.len() && b < new.len() {
        if same(&old[a], &new[b]) {
            pairs.push((a, b));
            a += 1;
            b += 1;
        } else if length[(a + 1) * width + b] >= length[a * width + b + 1] {
            a += 1;
        } else {
            b += 1;
        }
    }
    pairs
}

/// The changed words, joined where only white space is between them.
fn spans(line: &str, words: &[Range<usize>], changed: &[bool]) -> Vec<Span> {
    let mut spans: Vec<Span> = Vec::new();
    for (word, _) in words.iter().zip(changed).filter(|(_, changed)| **changed) {
        match spans.last_mut() {
            Some(last) if line[last.range.end..word.start].trim().is_empty() => last.range.end = word.end,
            _ => spans.push(Span { range: word.clone() }),
        }
    }
    spans
}

#[cfg(test)]
mod tests {
    use asya_for_git_model::{EndOfLine, LineNumbers};
    use proptest::prelude::*;

    use super::*;

    fn marked(old: &str, new: &str) -> (String, String) {
        let show = |line: &str, spans: Vec<Span>| {
            let mut out = line.to_owned();
            for span in spans.iter().rev() {
                out.insert(span.range.end, ']');
                out.insert(span.range.start, '[');
            }
            out
        };
        let (a, b) = changed_words(old, new);
        (show(old, a), show(new, b))
    }

    fn check(old: &str, new: &str, old_marked: &str, new_marked: &str) {
        assert_eq!(marked(old, new), (old_marked.to_owned(), new_marked.to_owned()));
    }

    #[test]
    fn words_are_marked() {
        check("let a = 1;", "let a = 2;", "let a = [1];", "let a = [2];");
        check("call(a, b)", "call(a, b, c)", "call(a, b)", "call(a, b[, c])");
        check("use old_name here", "use new_name here", "use [old_name] here", "use [new_name] here");
        check("one x two y three", "one p two q three", "one [x] two [y] three", "one [p] two [q] three");
        check("naïve süß text", "naïve saß text", "naïve [süß] text", "naïve [saß] text");
        check("日本語です", "日本人です", "日本[語]です", "日本[人]です");
    }

    #[test]
    fn neighbours_are_joined() {
        check("return the old value now", "return the new number now", "return the [old value] now", "return the [new number] now");
    }

    #[test]
    fn whitespace_counts() {
        check("  a b", "    a b", "[  ]a b", "[    ]a b");
    }

    #[test]
    fn lines_without_anything_in_common_get_no_marks() {
        check("completely different", "nothing alike", "completely different", "nothing alike");
        check("same", "same", "same", "same");
        check("", "a", "", "a");
    }

    #[test]
    fn long_lines_have_limits() {
        let long = "a ".repeat(LINE_MAX);
        assert_eq!(changed_words(&long, &format!("{long}b")), (Vec::new(), Vec::new()));
        // Too many words for the table: one mark over the middle.
        let old = format!("{}{}", "keep ".repeat(300), "a,".repeat(600));
        let new = format!("{}{}", "keep ".repeat(300), "b;".repeat(600));
        assert_eq!(changed_words(&old, &new).0, [Span { range: 1500..old.len() }]);
    }

    #[test]
    fn pairs_stay_in_their_run() {
        let kinds = "  --+ -++ +-".chars().map(|sign| DiffLine {
            kind: match sign {
                '-' => LineKind::Deleted,
                '+' => LineKind::Added,
                _ => LineKind::Context,
            },
            numbers: LineNumbers { old: None, new: None },
            bytes: Vec::new(),
            end: EndOfLine::Lf,
        });
        assert_eq!(paired_lines(&kinds.collect::<Vec<_>>()), [(2, 4), (6, 7)]);
    }

    proptest! {
        #[test]
        fn without_the_marks_both_are_the_same(
            old in proptest::collection::vec(proptest::sample::select(vec!["a", "b", " ", "ü", ",", "語", "_"]), 0..20),
            new in proptest::collection::vec(proptest::sample::select(vec!["a", "b", " ", "ü", ",", "語", "_"]), 0..20),
        ) {
            let (old, new) = (old.concat(), new.concat());
            let (a, b) = changed_words(&old, &new);
            let rest = |line: &str, spans: &[Span]| {
                let mut line = line.to_owned();
                for span in spans.iter().rev() {
                    line.replace_range(span.range.clone(), "");
                }
                line.retain(|c| c != ' ');
                line
            };
            if !a.is_empty() || !b.is_empty() {
                prop_assert_eq!(rest(&old, &a), rest(&new, &b));
            }
        }
    }
}
