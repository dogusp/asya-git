//! Text that strangers wrote, as it is shown: names, messages, titles. What can't be seen in it, or changes how its neighbours are seen, is written out,
//! in the same form as in the names of files and branches, which show themselves like that. Every screen goes through here, so that nothing in a
//! repository or at a service looks like something else. What is edited, copied or sent keeps the text as it is.

use asya_for_git_model::is_hidden;

/// One line: a summary, a title, the name of a person. Line ends and tabs become spaces.
pub(crate) fn line(text: &str) -> String {
    written(text, |c| match c {
        '\n' | '\r' | '\t' => Some(' '),
        _ => None,
    })
}

/// What the user has to agree to: nothing in it is left out, line ends and tabs neither.
pub(crate) fn whole(text: &str) -> String {
    written(text, |_| None)
}

/// A text of several lines: the body of a message. Line ends and tabs stay.
pub(crate) fn lines(text: &str) -> String {
    written(&text.replace("\r\n", "\n"), |c| matches!(c, '\n' | '\t').then_some(c))
}

/// What joins two emoji into one picture: a technician is a person, this and a computer.
const JOINER: char = '\u{200d}';

/// A picture that can be joined: from the blocks of emoji, and the few older signs that are joined with them. Letters, digits and everything else
/// that only looks like another text with something hidden in it are none.
fn is_picture(c: char) -> bool {
    matches!(c, '\u{1f300}'..='\u{1faff}' | '\u{2600}'..='\u{27bf}' | '\u{2b00}'..='\u{2bff}' | '\u{2194}'..='\u{21aa}')
}

/// Whether the joiner here stands between two emoji. Before it there can be a skin colour, which is an emoji too, or the sign U+FE0F for a coloured picture.
fn joins(before: &str, after: &str) -> bool {
    let before = before.strip_suffix('\u{fe0f}').unwrap_or(before);
    before.chars().next_back().is_some_and(is_picture) && after.chars().next().is_some_and(is_picture)
}

/// `keep` says what stands for a hidden character, if it is not to be written out.
fn written(text: &str, keep: impl Fn(char) -> Option<char>) -> String {
    let mut out = String::with_capacity(text.len());
    for (at, c) in text.char_indices() {
        if !is_hidden(c) || (c == JOINER && joins(&text[..at], &text[at + c.len_utf8()..])) {
            out.push(c);
        } else if let Some(other) = keep(c) {
            out.push(other);
        } else {
            out.push_str(&format!("\\u{{{:x}}}", u32::from(c)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use asya_for_git_model::BranchName;

    use super::*;

    #[test]
    fn nothing_hides_from_who_has_to_agree() {
        assert_eq!(whole("look\nThe hook x\r\t\u{202e}"), "look\\u{a}The hook x\\u{d}\\u{9}\\u{202e}");
    }

    #[test]
    fn what_turns_the_direction_or_hides_is_written_out() {
        assert_eq!(line("bow\u{202e}tsam\u{200b}"), "bow\\u{202e}tsam\\u{200b}");
        assert_eq!(line("ring\u{7}"), "ring\\u{7}");
        assert_eq!(line("sails\u{2066} up"), BranchName::new("sails\u{2066}-up").unwrap().to_string().replace('-', " "), "as in names");
    }

    #[test]
    fn plain_text_of_every_script_stays() {
        for text in ["A longer <b>bow</b>", "süß 日本 مرحبا", "⛵\u{fe0f}"] {
            assert_eq!((line(text), lines(text)), (text.to_owned(), text.to_owned()));
        }
    }

    #[test]
    fn joined_emoji_stay_one_picture() {
        // A technician, one with a skin colour, a family, a flag with U+FE0F before the joiner, a mended heart, one that turns its head.
        for text in [
            "🧑\u{200d}💻",
            "🧑🏽\u{200d}💻 rigging",
            "👩\u{200d}👩\u{200d}👧",
            "🏳\u{fe0f}\u{200d}🌈",
            "❤\u{fe0f}\u{200d}🩹",
            "🙂\u{200d}↔\u{fe0f}",
            "🧔\u{200d}♂\u{fe0f}",
        ] {
            assert_eq!((line(text), lines(text)), (text.to_owned(), text.to_owned()));
        }
    }

    #[test]
    fn a_joiner_anywhere_else_is_written_out() {
        for (text, wanted) in [
            ("bo\u{200d}w", "bo\\u{200d}w"),
            ("🧑\u{200d}", "🧑\\u{200d}"),
            ("\u{200d}🧑", "\\u{200d}🧑"),
            ("🧑\u{200d}bow", "🧑\\u{200d}bow"),
            ("1\u{200d}💻", "1\\u{200d}💻"),
            ("🧑\u{200d}\u{200d}💻", "🧑\\u{200d}\\u{200d}💻"),
            ("🧑\u{200d}\u{202e}💻", "🧑\\u{200d}\\u{202e}💻"),
            ("🧑\u{200b}💻", "🧑\\u{200b}💻"),
            ("🧑\u{2060}💻", "🧑\\u{2060}💻"),
        ] {
            assert_eq!((line(text), lines(text)), (wanted.to_owned(), wanted.to_owned()), "{wanted}");
        }
    }

    #[test]
    fn lines_stay_lines_only_in_a_text() {
        assert_eq!(line("bow\n\tmast"), "bow  mast");
        assert_eq!(lines("bow\r\n\tmast\rstern"), "bow\n\tmast\\u{d}stern");
    }
}
