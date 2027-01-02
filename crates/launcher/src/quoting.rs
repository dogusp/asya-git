//! Windows gives a program one line of text and no list, so the words are written in the way in which programs take it apart again
//! (<https://learn.microsoft.com/en-us/cpp/c-language/parsing-c-command-line-arguments>): each stands in quotes; before a quote, and at the end, every backslash
//! is doubled; a quote gets one more. No shell reads the line, so `&` and `%` are letters like any other.

const QUOTE: u16 = b'"' as u16;
const BACKSLASH: u16 = b'\\' as u16;
const SPACE: u16 = b' ' as u16;

/// The line with its zero at the end. None if there is a zero in the middle, or a quote in the name of the program, which no file has.
pub(crate) fn command_line(program: &[u16], words: &[Vec<u16>]) -> Option<Vec<u16>> {
    if program.contains(&QUOTE) || program.contains(&0) || words.iter().any(|word| word.contains(&0)) {
        return None;
    }
    // Backslashes are not doubled in the first one: it is read by a rule of its own.
    let mut line = vec![QUOTE];
    line.extend(program);
    line.push(QUOTE);
    for word in words {
        line.push(SPACE);
        add(&mut line, word);
    }
    line.push(0);
    Some(line)
}

fn add(line: &mut Vec<u16>, word: &[u16]) {
    line.push(QUOTE);
    let mut backslashes = 0;
    for &letter in word {
        if letter == QUOTE {
            line.extend(std::iter::repeat_n(BACKSLASH, backslashes + 1));
        }
        backslashes = if letter == BACKSLASH { backslashes + 1 } else { 0 };
        line.push(letter);
    }
    line.extend(std::iter::repeat_n(BACKSLASH, backslashes));
    line.push(QUOTE);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    fn line(words: &[&str]) -> String {
        let words: Vec<_> = words.iter().map(|word| wide(word)).collect();
        let line = command_line(&wide(r"C:\a b\asya-for-git.exe"), &words).unwrap();
        String::from_utf16(line.strip_suffix(&[0]).unwrap()).unwrap()
    }

    /// As Microsoft describes it, for the words after the first.
    fn taken_apart(line: &str) -> Vec<String> {
        let (mut words, mut word, mut is_quoted) = (Vec::new(), None::<String>, false);
        let mut letters = line.chars().peekable();
        while let Some(letter) = letters.next() {
            match letter {
                ' ' | '\t' if !is_quoted => words.extend(word.take()),
                '"' => {
                    word.get_or_insert_default();
                    is_quoted = !is_quoted;
                }
                '\\' => {
                    let mut count = 1;
                    while letters.next_if_eq(&'\\').is_some() {
                        count += 1;
                    }
                    let word = word.get_or_insert_default();
                    if letters.peek() == Some(&'"') {
                        word.extend(std::iter::repeat_n('\\', count / 2));
                        if count % 2 == 1 {
                            word.extend(letters.next());
                        }
                    } else {
                        word.extend(std::iter::repeat_n('\\', count));
                    }
                }
                other => word.get_or_insert_default().push(other),
            }
        }
        words.extend(word);
        words
    }

    #[test]
    fn words_are_written_as_programs_read_them() {
        const APP: &str = r#""C:\a b\asya-for-git.exe""#;
        assert_eq!(line(&[]), APP);
        for (word, written) in [
            (r"C:\boats", r#""C:\boats""#),
            (r"C:\a b\", r#""C:\a b\\""#),
            (r"\\nas\boats\\", r#""\\nas\boats\\\\""#),
            (r#"a"b"#, r#""a\"b""#),
            (r#"a\"b"#, r#""a\\\"b""#),
            ("", r#""""#),
            ("https://git.example/a?b=1&c=%PATH%", r#""https://git.example/a?b=1&c=%PATH%""#),
        ] {
            assert_eq!(line(&[word]), format!("{APP} {written}"), "{word}");
            assert_eq!(taken_apart(written), [word]);
        }
    }

    /// Every word of up to six of the letters that matter, each with a neighbour that must stay whole.
    #[test]
    fn every_word_comes_back() {
        let mut words = vec![String::new()];
        let mut from = 0;
        for _ in 0..6 {
            let until = words.len();
            for number in from..until {
                words.extend(['\\', '"', ' ', 'a'].map(|letter| format!("{}{letter}", words[number])));
            }
            from = until;
        }
        for word in &words {
            let word = word.as_str();
            let line = line(&[word, "next"]);
            let written = line.strip_prefix(r#""C:\a b\asya-for-git.exe" "#).unwrap();
            assert_eq!(taken_apart(written), [word, "next"], "{line}");
        }
    }

    #[test]
    fn what_can_not_be_written_is_refused() {
        assert_eq!(command_line(&wide("a"), &[wide("b\0c")]), None);
        assert_eq!(command_line(&wide("a\0"), &[]), None);
        assert_eq!(command_line(&wide(r#"a" b"#), &[]), None);
    }
}
