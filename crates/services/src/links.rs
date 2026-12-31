//! Addresses: next pages, pages for people, and what may be in them.

use asya_for_git_model::Host;
use reqwest::header::{HeaderMap, LINK};
use url::Url;

/// The address of the next page in the `Link` headers (RFC 8288).
pub(crate) fn next(headers: &HeaderMap) -> Option<String> {
    headers.get_all(LINK).iter().filter_map(|value| value.to_str().ok()).find_map(next_in)
}

fn next_in(value: &str) -> Option<String> {
    let mut rest = value;
    // An address may have commas and semicolons in it, so the brackets lead.
    while let Some((_, after)) = rest.split_once('<') {
        let (address, after) = after.split_once('>')?;
        let end = end_of_parameters(after);
        let is_next = after[..end].split(';').filter_map(|parameter| parameter.split_once('=')).any(|(name, value)| {
            name.trim().eq_ignore_ascii_case("rel")
                && value.trim().trim_matches('"').split_ascii_whitespace().any(|word| word.eq_ignore_ascii_case("next"))
        });
        if is_next {
            return Some(address.to_owned());
        }
        rest = &after[end..];
    }
    None
}

/// Where the comma stands that ends a link, outside of quotes.
fn end_of_parameters(text: &str) -> usize {
    let mut is_quoted = false;
    for (at, byte) in text.bytes().enumerate() {
        match byte {
            b'"' => is_quoted = !is_quoted,
            b',' if !is_quoted => return at,
            _ => {}
        }
    }
    text.len()
}

/// Bytes for the path or a value of an address: everything but letters, digits and `-._~` is encoded, a slash on request.
pub(crate) fn encoded(bytes: &[u8], keeps_slashes: bool) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &byte in bytes {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) || (keeps_slashes && byte == b'/') {
            out.push(char::from(byte));
        } else {
            const DIGITS: &[u8; 16] = b"0123456789ABCDEF";
            out.extend(['%', char::from(DIGITS[usize::from(byte >> 4)]), char::from(DIGITS[usize::from(byte & 15)])]);
        }
    }
    out
}

/// An address for people that a stranger may have written: only over HTTPS and without a name or password in it.
pub(crate) fn safe(given: Option<&str>) -> Option<String> {
    let url = Url::parse(given?).ok()?;
    (url.scheme() == "https" && url.username().is_empty() && url.password().is_none() && url.host_str().is_some()).then(|| url.into())
}

/// A page the service gives for one of its own things. Any other address could be used to lead the user away.
pub(crate) fn own(host: &Host, given: Option<&str>) -> Option<String> {
    let page = safe(given)?;
    let (url, home) = (Url::parse(&page).ok()?, Url::parse(&host.url()).ok()?);
    let folder = home.path().trim_end_matches('/');
    let is_inside =
        url.origin() == home.origin() && url.path().strip_prefix(folder).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
    is_inside.then_some(page)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn the_next_page_is_found() {
        for (value, wanted) in [
            // docs.github.com/en/rest/using-the-rest-api/using-pagination-in-the-rest-api
            (
                "<https://api.github.com/repositories/1300192/issues?page=2>; rel=\"prev\", \
                 <https://api.github.com/repositories/1300192/issues?page=4>; rel=\"next\", \
                 <https://api.github.com/repositories/1300192/issues?page=515>; rel=\"last\"",
                Some("https://api.github.com/repositories/1300192/issues?page=4"),
            ),
            // docs.gitlab.com/api/rest, "Keyset-based pagination"
            (
                "<https://gitlab.example.com/api/v4/projects?pagination=keyset&per_page=50&order_by=id&sort=asc&id_after=42>; rel=\"next\"",
                Some("https://gitlab.example.com/api/v4/projects?pagination=keyset&per_page=50&order_by=id&sort=asc&id_after=42"),
            ),
            ("<https://a.example/?a=1,2;b>; title=\"x, y; rel=next\"; REL=\"last Next\"", Some("https://a.example/?a=1,2;b")),
            ("<https://a.example/>; rel=next", Some("https://a.example/")),
            ("<https://a.example/>; title=\"rel=next\"", None),
            ("<https://a.example/>; rel=\"prev\"", None),
            ("<https://a.example/", None),
            ("", None),
        ] {
            assert_eq!(next_in(value).as_deref(), wanted, "{value}");
        }
    }

    #[test]
    fn everything_with_a_meaning_is_encoded() {
        assert_eq!(encoded("feat/a b#1?é%".as_bytes(), true), "feat/a%20b%231%3F%C3%A9%25");
        assert_eq!(encoded(b"a/b", false), "a%2Fb");
    }

    #[test]
    fn pages_are_only_those_of_the_service() {
        let host = Host::parse("git.example/gitlab").unwrap();
        for given in ["https://git.example/gitlab/a/b", "https://git.example/gitlab"] {
            assert_eq!(own(&host, Some(given)).as_deref(), Some(given));
        }
        for given in [
            "http://git.example/gitlab/a",
            "https://git.example/other",
            "https://git.example/gitlab-evil/a",
            "https://git.example/gitlab/../other",
            "https://git.example.evil.example/gitlab/a",
            "https://user@git.example/gitlab/a",
            "javascript:alert(1)",
            "file:///etc/passwd",
            "",
        ] {
            assert_eq!(own(&host, Some(given)), None, "{given}");
        }
        assert_eq!(safe(Some("https://ci.example/run/1")).as_deref(), Some("https://ci.example/run/1"));
        assert_eq!(safe(Some("https://a:b@ci.example/run/1")), None);
        assert_eq!(safe(None), None);
    }

    proptest! {
        #[test]
        fn nothing_makes_it_fall(value in "[<>;,=\"a-z éß]{0,60}") {
            let _ = next_in(&value);
        }

        #[test]
        fn a_next_page_among_others_is_found(before in "[a-z0-9/?&=,;.]{0,30}", next in "[a-z0-9/?&=,;.]{1,30}") {
            let value = format!("<https://a.example/{before}>; rel=\"prev\", <https://a.example/{next}>; rel=\"next\"");
            prop_assert_eq!(next_in(&value), Some(format!("https://a.example/{next}")));
        }

        #[test]
        fn encoding_can_be_undone(text in "\\PC{0,40}") {
            let url = Url::parse(&format!("https://a.example/?q={}", encoded(text.as_bytes(), false))).unwrap();
            prop_assert_eq!(url.query_pairs().next().unwrap().1, text);
        }
    }
}
