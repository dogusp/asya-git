//! Names of files in a patch: Git puts those with special characters in quotes, as C does.

/// Reads a quoted name that starts at the first byte. Gives the name and what follows the closing quote.
pub(crate) fn unquote(text: &[u8]) -> Option<(Vec<u8>, &[u8])> {
    let mut rest = text.strip_prefix(b"\"")?;
    let mut name = Vec::new();
    loop {
        let (&byte, after) = rest.split_first()?;
        rest = after;
        match byte {
            b'"' => return Some((name, rest)),
            b'\\' => {
                let (&escaped, after) = rest.split_first()?;
                rest = after;
                name.push(match escaped {
                    b'a' => 7,
                    b'b' => 8,
                    b't' => b'\t',
                    b'n' => b'\n',
                    b'v' => 11,
                    b'f' => 12,
                    b'r' => b'\r',
                    b'"' | b'\\' => escaped,
                    b'0'..=b'3' => {
                        let (&[second, third], after) = rest.split_first_chunk::<2>()?;
                        if !matches!((second, third), (b'0'..=b'7', b'0'..=b'7')) {
                            return None;
                        }
                        rest = after;
                        ((escaped - b'0') << 6) | ((second - b'0') << 3) | (third - b'0')
                    }
                    _ => return None,
                });
            }
            _ => name.push(byte),
        }
    }
}

/// A name that fills the whole text, quoted or not.
pub(crate) fn plain(text: &[u8]) -> Option<Vec<u8>> {
    if text.starts_with(b"\"") { unquote(text).filter(|(_, rest)| rest.is_empty()).map(|(name, _)| name) } else { Some(text.to_vec()) }
}

/// The name after `--- ` or `+++ `. The outer option is empty if it can't be read, the inner one for `/dev/null`.
#[allow(clippy::option_option, reason = "unreadable and absent are two answers")]
pub(crate) fn side(text: &[u8], prefix: &[u8]) -> Option<Option<Vec<u8>>> {
    // Git ends a name with a space in it with a tab, for programs that would stop at the space.
    let text = text.strip_suffix(b"\t").unwrap_or(text);
    if text == b"/dev/null" {
        return Some(None);
    }
    plain(text)?.strip_prefix(prefix).map(|name| Some(name.to_vec()))
}

/// The name in `a/name b/name`. Only used where both are the same: a file with two names has header lines of its own that say them.
pub(crate) fn both(text: &[u8]) -> Option<Vec<u8>> {
    if text.starts_with(b"\"") {
        let (old, rest) = unquote(text)?;
        let new = plain(rest.strip_prefix(b" ")?)?;
        let name = old.strip_prefix(b"a/")?;
        return (new.strip_prefix(b"b/")? == name).then(|| name.to_vec());
    }
    let length = text.len().checked_sub(5)? / 2;
    let name = text.strip_prefix(b"a/")?.get(..length)?;
    (text[2 + length..].strip_prefix(b" b/")? == name).then(|| name.to_vec())
}

/// A name as Git writes it: in quotes if something in it could be misread.
pub(crate) fn quoted(prefix: &[u8], name: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(prefix.len() + name.len() + 2);
    let special = |byte: u8| !(0x20..0x7f).contains(&byte) || matches!(byte, b'"' | b'\\');
    if !name.iter().copied().any(special) {
        out.extend_from_slice(prefix);
        out.extend_from_slice(name);
        return out;
    }
    out.push(b'"');
    out.extend_from_slice(prefix);
    for &byte in name {
        match byte {
            b'"' | b'\\' => out.extend_from_slice(&[b'\\', byte]),
            _ if special(byte) => out.extend_from_slice(&[b'\\', b'0' + (byte >> 6), b'0' + ((byte >> 3) & 7), b'0' + (byte & 7)]),
            _ => out.push(byte),
        }
    }
    out.push(b'"');
    out
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn quotes_are_read() {
        assert_eq!(plain(br#""a\tb\303\274\"\\""#).unwrap(), "a\tb\u{fc}\"\\".as_bytes());
        assert_eq!(plain(b"with space").unwrap(), b"with space");
        for broken in [&br#""open"#[..], br#""a" b"#, br#""\9""#, br#""\400""#, br#""\18""#, br#""\"#, br#""\1"#, b"\"\\38"] {
            assert_eq!(plain(broken), None, "{broken:?}");
        }
    }

    #[test]
    fn a_name_that_looks_like_two() {
        assert_eq!(both(b"a/x b/x b/x b/x").unwrap(), b"x b/x");
        assert_eq!(both(br#""a/\t" "b/\t""#).unwrap(), b"\t");
        for broken in [&b""[..], b"a/ b", b"a/x b/y", b"x x", b"a/x  b/x", br#""a/\t" b/x"#, br#""a/x""#] {
            assert_eq!(both(broken), None, "{broken:?}");
        }
    }

    #[test]
    fn the_tab_after_a_space_goes() {
        assert_eq!(side(b"a/sp ace\t", b"a/"), Some(Some(b"sp ace".to_vec())));
        assert_eq!(side(b"/dev/null", b"a/"), Some(None));
        assert_eq!(side(b"elsewhere", b"a/"), None);
    }

    proptest! {
        #[test]
        fn a_written_name_is_read_again(name in proptest::collection::vec(any::<u8>(), 1..40)) {
            let written = quoted(b"a/", &name);
            prop_assert!(!written.contains(&b'\n'));
            prop_assert_eq!(side(&written, b"a/"), Some(Some(name.clone())));
            let header = [quoted(b"a/", &name), quoted(b"b/", &name)].join(&b' ');
            prop_assert_eq!(both(&header), Some(name));
        }

        #[test]
        fn nothing_makes_it_panic(text in proptest::collection::vec(any::<u8>(), 0..40)) {
            let _ = (plain(&text), both(&text), side(&text, b"a/"), unquote(&text));
        }
    }
}
