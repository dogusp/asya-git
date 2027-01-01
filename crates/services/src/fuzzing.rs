//! The readers that all services share, for the targets in `fuzz/`. Only there in such a build, and nothing of the app may use it.

use std::time::SystemTime;

use reqwest::header::{HeaderMap, HeaderValue, LINK, RETRY_AFTER};

use crate::{glob, limits::Told, links, text, time};

/// The body of a refusal. What is shown of it never has the token in it.
///
/// # Panics
/// If it has: that is what the target looks for.
pub fn refusal(body: &[u8]) {
    const TOKEN: &str = "made-up-t0ken-of-nobody";
    if let Some(words) = text::words(body) {
        let shown = text::cleaned(&format!("{words}{TOKEN}"), Some(TOKEN));
        assert!(!shown.contains(TOKEN), "the token is shown");
    }
}

/// Headers and single values.
pub fn values(value: &str) {
    let _ = time::read(value);
    let _ = links::safe(Some(value));
    if let Ok(header) = HeaderValue::from_str(value) {
        let mut headers = HeaderMap::new();
        for name in [LINK, RETRY_AFTER] {
            headers.insert(name, header.clone());
        }
        for name in ["x-ratelimit-reset", "x-ratelimit-remaining", "x-ratelimit-limit"] {
            headers.insert(name, header.clone());
        }
        let _ = links::next(&headers);
        let told = Told::read(&headers, SystemTime::UNIX_EPOCH);
        let _ = told.refuses(403, Some(value));
    }
}

/// A rule's pattern and the name of a branch.
pub fn pattern(pattern: &str, name: &str) {
    let _ = glob::simple(pattern, name);
    let _ = glob::of_paths(pattern, name);
}
