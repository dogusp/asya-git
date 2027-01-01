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

/// A text of several lines: the body of a message. Line ends and tabs stay.
pub(crate) fn lines(text: &str) -> String {
    written(&text.replace("\r\n", "\n"), |c| matches!(c, '\n' | '\t').then_some(c))
}

/// `keep` says what stands for a hidden character, if it is not to be written out.
fn written(text: &str, keep: impl Fn(char) -> Option<char>) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if !is_hidden(c) {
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
    fn lines_stay_lines_only_in_a_text() {
        assert_eq!(line("bow\n\tmast"), "bow  mast");
        assert_eq!(lines("bow\r\n\tmast\rstern"), "bow\n\tmast\\u{d}stern");
    }
}
