//! The parser of what the browser brings back, for the targets in `fuzz/`. Only there in such a build, and nothing of the app may use it.

use crate::{
    answer::{self, Answer, Expected},
    pkce::State,
};

/// Path and query of a request. Nothing counts as an answer without the state that was sent.
///
/// # Panics
/// If something does: that is what the target looks for.
pub fn answer(path: &str, query: &str) {
    const STATE: &str = "made-up-state";
    let expected = Expected { path: "/callback".to_owned(), state: State::of(STATE), issuer: "https://git.example".to_owned() };
    if let Ok(answer) = answer::read(path, Some(query), &expected) {
        // The state can be written with `%41` too, so only its length is looked at.
        assert!(path == "/callback" && query.len() > STATE.len(), "taken without a state");
        assert!(!matches!(answer, Answer::Refused(word) if word.contains(['<', '\n'])), "a word that is none");
    }
}
