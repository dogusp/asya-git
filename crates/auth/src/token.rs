//! A token in memory.

use std::fmt;

use secrecy::{ExposeSecret as _, SecretString};

/// Longer than any token a service gives.
const LONGEST: usize = 16 * 1024;

/// A token. It prints nothing and is wiped when it is dropped.
#[derive(Clone)]
pub struct Token(SecretString);

impl Token {
    /// None if it is no token: empty, far too long, or with anything in it but visible ASCII. A line end would add a line of its own to what
    /// `git` or a server is told.
    pub(crate) fn new(text: String) -> Option<Self> {
        let good = !text.is_empty() && text.len() <= LONGEST && text.bytes().all(|byte| byte.is_ascii_graphic());
        let secret = SecretString::from(text);
        good.then_some(Self(secret))
    }

    /// The token itself. Only for `git`'s question and a request's header.
    #[must_use]
    pub fn expose(&self) -> &str {
        self.0.expose_secret()
    }

    pub(crate) fn is_same(&self, other: &Self) -> bool {
        same(self.expose(), other.expose())
    }
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token([hidden])")
    }
}

/// Compares without stopping at the first difference, so that the time taken doesn't tell how much of a guess was right.
pub(crate) fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0_u8, |difference, (a, b)| difference | (a ^ b)) == 0
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn it_never_shows() {
        let token = Token::new("gho_secret".to_owned()).unwrap();
        assert_eq!(format!("{token:?}"), "Token([hidden])");
        assert_eq!(token.expose(), "gho_secret");
        assert_eq!(token.clone().expose(), "gho_secret");
    }

    #[test]
    fn what_could_add_a_line_is_no_token() {
        for text in ["", "a b", "a\nhost=evil.example", "a\r", "a\0", "é"] {
            assert!(Token::new(text.to_owned()).is_none(), "{text:?}");
        }
        assert!(Token::new("a".repeat(LONGEST)).is_some());
        assert!(Token::new("a".repeat(LONGEST + 1)).is_none());
    }

    proptest! {
        #[test]
        fn comparing_agrees_with_equality(a in "[ab]{0,4}", b in "[ab]{0,4}") {
            prop_assert_eq!(same(&a, &b), a == b);
        }
    }
}
