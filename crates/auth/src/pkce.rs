//! The random values of one sign-in: `state`, and the pair of PKCE (RFC 7636, method `S256`).

use std::fmt;

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use secrecy::{ExposeSecret as _, SecretString, zeroize::Zeroize as _};
use sha2::{Digest as _, Sha256};

use crate::{AuthError, token::same};

/// 256 random bits: 43 characters, the shortest verifier RFC 7636 §4.1 allows and its own example.
fn random() -> Result<SecretString, AuthError> {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| AuthError::NoRandomNumbers)?;
    let text = URL_SAFE_NO_PAD.encode(bytes);
    bytes.zeroize();
    Ok(SecretString::from(text))
}

/// Shows, when the code is redeemed, that it was us who asked for it.
pub(crate) struct Pkce {
    verifier: SecretString,
}

impl Pkce {
    pub(crate) fn new() -> Result<Self, AuthError> {
        random().map(|verifier| Self { verifier })
    }

    pub(crate) fn verifier(&self) -> &str {
        self.verifier.expose_secret()
    }

    /// What goes to the browser.
    pub(crate) fn challenge(&self) -> String {
        URL_SAFE_NO_PAD.encode(Sha256::digest(self.verifier().as_bytes()))
    }
}

impl fmt::Debug for Pkce {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Pkce([hidden])")
    }
}

/// The browser's answer counts only with this value in it.
#[derive(Clone)]
pub(crate) struct State(SecretString);

impl State {
    pub(crate) fn new() -> Result<Self, AuthError> {
        random().map(Self)
    }

    #[cfg(any(test, fuzzing))]
    pub(crate) fn of(text: &str) -> Self {
        Self(SecretString::from(text.to_owned()))
    }

    pub(crate) fn text(&self) -> &str {
        self.0.expose_secret()
    }

    pub(crate) fn is(&self, other: &str) -> bool {
        same(self.text(), other)
    }
}

impl fmt::Debug for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("State([hidden])")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_challenge_is_that_of_the_rfc() {
        // RFC 7636, appendix B.
        let pkce = Pkce { verifier: SecretString::from("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".to_owned()) };
        assert_eq!(pkce.challenge(), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }

    #[test]
    fn values_are_long_new_and_hidden() {
        let (one, two) = (Pkce::new().unwrap(), Pkce::new().unwrap());
        assert_eq!(one.verifier().len(), 43);
        assert_ne!(one.verifier(), two.verifier());
        assert!(!format!("{one:?}").contains(one.verifier()));
        let state = State::new().unwrap();
        assert_eq!(state.text().len(), 43);
        assert!(state.is(&state.text().to_owned()));
        assert!(!state.is(""));
        assert!(!state.is(one.verifier()));
        assert!(!format!("{state:?}").contains(state.text()));
    }
}
