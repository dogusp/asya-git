//! Finding a piece in the words of git.

/// What follows the first place of `words`.
pub(super) fn after<'a>(text: &'a str, words: &str) -> Option<&'a str> {
    Some(text.split_once(words)?.1)
}

/// What stands between two pieces, on one line.
pub(super) fn between<'a>(text: &'a str, start: &str, end: &str) -> Option<&'a str> {
    text.lines().find_map(|line| Some(after(line, start)?.split_once(end)?.0))
}

/// What stands between the first quote and the last.
pub(super) fn quoted(text: &str) -> Option<&str> {
    let rest = after(text, "'")?;
    Some(&rest[..rest.rfind('\'')?])
}

pub(super) fn last_line_with<'a>(text: &'a str, words: &str) -> Option<&'a str> {
    text.lines().rfind(|line| line.contains(words))
}

/// The lines with a tab before them that follow each line with `words`: how git lists files.
pub(super) fn indented_after<'a>(text: &'a str, words: &str) -> Vec<&'a str> {
    let mut found = Vec::new();
    let mut listing = false;
    for line in text.lines() {
        match line.strip_prefix('\t') {
            Some(name) if listing => found.push(name),
            _ => listing = line.contains(words),
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_are_found() {
        assert_eq!(between("x\na 'b' c", "a '", "' c"), Some("b"));
        assert_eq!(between("a 'b\n' c", "a '", "' c"), None);
        assert_eq!(quoted("in 'it's' here"), Some("it's"));
        assert_eq!(quoted("in ' here"), None);
        assert_eq!(indented_after("\tno\nlist:\n\ta\n\tb\nend\n\tno", "list"), ["a", "b"]);
    }
}
