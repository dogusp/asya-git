//! The lines a run writes, handed on while it still runs: plain text, without secrets.

use tokio::sync::mpsc::{OwnedPermit, Sender};

use crate::failure;

/// Who hears them. A hook can write faster than anybody reads, and for ever. So the channel has a limit, and what finds no room is left out and counted.
pub(crate) struct Live {
    to: Sender<String>,
    /// Room for the word at the end about what was left out.
    last: Option<OwnedPermit<String>>,
    left_out: usize,
    /// The key that this run may ask us with. A program it starts could write it.
    key: Option<String>,
}

impl Live {
    pub(crate) fn new(to: Sender<String>, key: Option<&str>) -> Self {
        let last = to.clone().try_reserve_owned().ok();
        Self { to, last, left_out: 0, key: key.filter(|key| !key.is_empty()).map(str::to_owned) }
    }

    /// A whole line: a secret of which only a part stands in it would not be known as one.
    pub(crate) fn tell(&mut self, line: &[u8]) {
        if self.left_out > 0 && self.to.try_send(left_out(self.left_out)).is_ok() {
            self.left_out = 0;
        }
        // Without room there is no need to read it. Nobody listening any more is no room either, and git goes on all the same.
        if self.left_out > 0 || self.to.capacity() == 0 {
            self.leave_out();
            return;
        }
        // What is for a terminal goes first, as it can stand in the middle of a secret.
        let mut text = plain(&String::from_utf8_lossy(line));
        if let Some(key) = &self.key {
            text = text.replace(key, "***");
        }
        if self.to.try_send(failure::without_secrets(&text)).is_err() {
            self.leave_out();
        }
    }

    /// A line that can't be told.
    pub(crate) fn leave_out(&mut self) {
        self.left_out = self.left_out.saturating_add(1);
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        if let Some(last) = self.last.take().filter(|_| self.left_out > 0) {
            last.send(left_out(self.left_out));
        }
    }
}

fn left_out(count: usize) -> String {
    if count == 1 { "[1 line left out]".into() } else { format!("[{count} lines left out]") }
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
        let (sender, mut receiver) = mpsc::channel(4);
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
        let (sender, _) = mpsc::channel(4);
        Live::new(sender, None).tell(b"alone");
    }

    #[test]
    fn what_finds_no_room_is_counted() {
        let (sender, mut receiver) = mpsc::channel(4);
        let mut live = Live::new(sender, None);
        for number in 1..=1000 {
            live.tell(number.to_string().as_bytes());
        }
        let mut read = || receiver.try_recv().unwrap();
        assert_eq!([read(), read()], ["1", "2"]);
        live.tell(b"later");
        assert_eq!([read(), read(), read()], ["3", "[997 lines left out]", "later"]);
        live.leave_out();
        drop(live);
        assert_eq!(read(), "[1 line left out]");
        assert!(receiver.try_recv().is_err());
    }
}
