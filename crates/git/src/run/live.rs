//! The lines a run writes, handed on while it still runs: plain text, without secrets.

use tokio::sync::mpsc::UnboundedSender;

use crate::failure;

/// Who hears them.
pub(crate) struct Live {
    to: UnboundedSender<String>,
    /// The key that this run may ask us with. A program it starts could write it.
    key: Option<String>,
}

impl Live {
    pub(crate) fn new(to: UnboundedSender<String>, key: Option<&str>) -> Self {
        Self { to, key: key.filter(|key| !key.is_empty()).map(str::to_owned) }
    }

    /// A whole line: a secret of which only a part stands in it would not be known as one.
    pub(crate) fn tell(&self, line: &[u8]) {
        // What is for a terminal goes first, as it can stand in the middle of a secret.
        let mut text = plain(&String::from_utf8_lossy(line));
        if let Some(key) = &self.key {
            text = text.replace(key, "***");
        }
        // Nobody listens any more: git goes on all the same.
        let _ = self.to.send(failure::without_secrets(&text));
    }
}

/// Without colours and whatever else is meant for a terminal.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(next) = chars.next() {
        match next {
            '\u{1b}' => match chars.next() {
                // `ESC [`, numbers, and one sign that ends it.
                Some('[') => while chars.next().is_some_and(|inner| !('@'..='~').contains(&inner)) {},
                // A title or a link: up to a bell or `ESC \`.
                Some(']') => {
                    while let Some(inner) = chars.next() {
                        if inner == '\u{7}' || inner == '\u{1b}' && chars.next_if_eq(&'\\').is_some() {
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\t' => out.push(next),
            _ if next.is_control() => {}
            _ => out.push(next),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use tokio::sync::mpsc;

    use super::*;

    fn told(key: Option<&str>, line: &[u8]) -> String {
        let (sender, mut receiver) = mpsc::unbounded_channel();
        Live::new(sender, key).tell(line);
        receiver.try_recv().unwrap()
    }

    #[test]
    fn a_line_is_plain_text() {
        assert_eq!(told(None, b"\x1b[1;31mred\x1b[0m\tand \x1b]8;;https://boats.example\x1b\\a link\x1b]8;;\x07\x08."), "red\tand a link.");
        assert_eq!(told(None, "ma\u{f1}ana \u{26f5}".as_bytes()), "ma\u{f1}ana \u{26f5}");
        assert_eq!(told(None, b"odd \xff"), "odd \u{fffd}");
        for unfinished in [&b"end\x1b"[..], b"end\x1b[3", b"end\x1b]0;title"] {
            assert_eq!(told(None, unfinished), "end");
        }
    }

    #[test]
    fn no_secret_is_in_a_line() {
        assert_eq!(told(Some("one-time"), b"key one-\x1b[0mtime, one-time"), "key ***, ***");
        assert_eq!(told(Some(""), b"as it is"), "as it is");
        let line = told(None, b"to https://mara:hunter2hunter2@git.example/boats.git");
        assert!(!line.contains("hunter2") && line.contains("git.example/boats.git"), "{line}");
    }

    #[test]
    fn nobody_listening_is_no_error() {
        let (sender, _) = mpsc::unbounded_channel();
        Live::new(sender, None).tell(b"alone");
    }
}
