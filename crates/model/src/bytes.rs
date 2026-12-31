//! Bytes as Git gives them, and how they become an argument for a program.

use std::ffi::OsString;

/// A name that this system can't pass on: Windows takes only Unicode, and Git may hold any bytes.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("this name has characters that this system can't use")]
pub struct NotOnThisSystem;

/// The bytes as an argument for a program.
#[cfg(unix)]
#[allow(clippy::unnecessary_wraps, reason = "it can fail on Windows")]
pub(crate) fn to_os_string(bytes: &[u8]) -> Result<OsString, NotOnThisSystem> {
    use std::os::unix::ffi::OsStringExt;
    Ok(OsString::from_vec(bytes.to_vec()))
}

/// The bytes as an argument for a program.
#[cfg(not(unix))]
pub(crate) fn to_os_string(bytes: &[u8]) -> Result<OsString, NotOnThisSystem> {
    std::str::from_utf8(bytes).map(OsString::from).map_err(|_| NotOnThisSystem)
}

/// The bytes as text for people. What is no text, controls and what turns the direction of writing are made visible, so that a name can't look
/// like another one.
pub(crate) fn shown(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        for c in chunk.valid().chars() {
            if is_hidden(c) {
                out.push_str(&format!("\\u{{{:x}}}", u32::from(c)));
            } else {
                out.push(c);
            }
        }
        for byte in chunk.invalid() {
            out.push_str(&format!("\\x{byte:02x}"));
        }
    }
    out
}

/// Whether a character is not seen or changes how others are seen: controls, what turns the direction of writing, and what takes no room. Names, messages
/// and diffs use this one list. U+FE0F is left out: ordinary emoji carry it. Tabs and line ends count as controls, so whoever shows text handles
/// them first.
#[must_use]
pub fn is_hidden(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{180b}'..='\u{180f}'
            | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{3164}'
            | '\u{fe00}'..='\u{fe0e}' | '\u{feff}' | '\u{ffa0}' | '\u{fff9}'..='\u{fffb}'
            | '\u{e0000}'..='\u{e007f}' | '\u{e0100}'..='\u{e01ef}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_stays() {
        assert_eq!(shown("süß/日本.txt".as_bytes()), "süß/日本.txt");
    }

    #[test]
    fn what_is_hidden_is_shown() {
        assert_eq!(shown("a\u{202e}b\n".as_bytes()), "a\\u{202e}b\\u{a}");
        assert_eq!(shown(b"a\xffb"), "a\\xffb");
        assert_eq!(shown("a\u{e0101}\u{3164}".as_bytes()), "a\\u{e0101}\\u{3164}");
        assert_eq!(shown("\u{2764}\u{fe0f}".as_bytes()), "\u{2764}\u{fe0f}");
    }

    #[cfg(unix)]
    #[test]
    fn any_bytes_become_an_argument() {
        use std::os::unix::ffi::OsStrExt;
        assert_eq!(to_os_string(b"a\xff").unwrap().as_bytes(), b"a\xff");
    }

    #[cfg(windows)]
    #[test]
    fn only_text_becomes_an_argument() {
        assert_eq!(to_os_string(b"a\xff"), Err(NotOnThisSystem));
        assert_eq!(to_os_string("ş".as_bytes()).unwrap(), "ş");
    }
}
