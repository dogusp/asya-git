//! Taking tokens and passwords out of a text before anybody sees or keeps it.

/// How the tokens of the services start. A token without such a start is found by where it stands.
const STARTS: &[&str] = &[
    "ghp_",
    "gho_",
    "ghu_",
    "ghs_",
    "ghr_",
    "github_pat_",
    "glpat-",
    "gloas-",
    "gldt-",
    "glptt-",
    "glrt-",
    "ATBB",
    "ATCTT",
    "ATATT",
    "BBDC-",
];
/// A name in an address or a header whose value is one.
const NAMES: &[&str] = &["access_token=", "private_token=", "refresh_token=", "client_secret=", "password=", "token=", "Bearer ", "Basic "];
const HIDDEN: &str = "***";
/// Shorter than any token, longer than a word that only happens to start like one.
const SHORTEST: usize = 10;

/// The text without passwords in addresses and without anything that looks like a token of a service.
#[must_use]
pub fn without_secrets(text: &str) -> String {
    let text = without_users(text);
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    let mut in_word = false;
    while let Some(first) = rest.chars().next() {
        if !in_word && STARTS.iter().any(|start| rest.starts_with(start)) {
            let end = end_of_token(rest);
            if end >= SHORTEST {
                out.push_str(HIDDEN);
                rest = &rest[end..];
                continue;
            }
        }
        if let Some(name) = NAMES.iter().find(|name| starts_with_name(rest, name)) {
            let (name, value) = rest.split_at(name.len());
            let end = end_of_token(value);
            out.push_str(name);
            if end > 0 {
                out.push_str(HIDDEN);
            }
            rest = &value[end..];
            in_word = false;
            continue;
        }
        out.push(first);
        in_word = first.is_ascii_alphanumeric();
        rest = &rest[first.len_utf8()..];
    }
    out
}

fn starts_with_name(text: &str, name: &str) -> bool {
    text.as_bytes().get(..name.len()).is_some_and(|start| start.eq_ignore_ascii_case(name.as_bytes()))
}

fn end_of_token(text: &str) -> usize {
    text.find(|c: char| !(c.is_ascii_alphanumeric() || "_-=.+/~%:".contains(c))).unwrap_or(text.len())
}

/// `https://name:password@host` as `https://host`. Over HTTP the name can be the token itself; the one of SSH says nothing and stays.
fn without_users(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("://") {
        let (before, address) = rest.split_at(at + 3);
        out.push_str(before);
        let user = end_of_password(address).or_else(|| {
            let host = &address[..address.find(|c: char| c.is_whitespace() || "/?#'\"<>".contains(c)).unwrap_or(address.len())];
            host.rfind('@')
        });
        if let Some(user) = user {
            if before.ends_with("ssh://") {
                let name = address[..user].split(':').next().unwrap_or_default();
                out.push_str(name);
                out.push('@');
            }
            rest = &address[user + 1..];
        } else {
            rest = address;
        }
    }
    out.push_str(rest);
    out
}

/// Where the `@` behind a password stands. A password can have quotes, spaces, slashes and `@` in it, and nothing says where it ends, so everything up to the last
/// `@` before the next address or the end of the line goes: too much rather than a piece of it left.
fn end_of_password(address: &str) -> Option<usize> {
    let whole = &address[..address.find('\n').unwrap_or(address.len())];
    let line = &whole[..next_address(whole).unwrap_or(whole.len())];
    let (name, after) = line.split_once(':')?;
    // An address of numbers, `[::1]`, or a colon that stands later in the sentence.
    if name.contains(|c: char| c.is_whitespace() || "[/?#'\"<>".contains(c)) {
        return None;
    }
    let port = &after[..after.find(|c: char| c.is_whitespace() || "/?#'\"<>".contains(c)).unwrap_or(after.len())];
    let is_port = !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit());
    if is_port { None } else { line.rfind('@').or_else(|| whole.rfind('@')) }
}

/// Where another address starts in this line: `://` with a word before it, and a space or a quote before that.
fn next_address(line: &str) -> Option<usize> {
    line.match_indices("://").find_map(|(at, _)| {
        let start = line[..at].trim_end_matches(|c: char| c.is_ascii_alphanumeric() || "+-.".contains(c)).len();
        (start < at && line[..start].ends_with(|c: char| c.is_whitespace() || "'\"<(".contains(c))).then_some(start)
    })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn addresses_lose_their_passwords() {
        for (text, wanted) in [
            ("fatal: 'https://mara:pass@git.example/a' x", "fatal: 'https://git.example/a' x"),
            ("https://tok3n@git.example:8443/a", "https://git.example:8443/a"),
            ("https://mara:p@ss@git.example/a", "https://git.example/a"),
            ("https://mara:p/ss@git.example/a", "https://git.example/a"),
            ("ssh://git:pass@git.example/a", "ssh://git@git.example/a"),
            ("https://git.example/@scope/a https://git.example:8443/@b", "https://git.example/@scope/a https://git.example:8443/@b"),
            ("https://[::1]:80/@a", "https://[::1]:80/@a"),
            ("fatal: 'https://mara:it's \"a <pass> word@git.example/a': x", "fatal: 'https://git.example/a': x"),
            ("'https://mara:a b@git.example/a' to 'https://mara:c d@other.example'", "'https://git.example/a' to 'https://other.example'"),
            ("https://git.example/a: ask me@git.example", "https://git.example/a: ask me@git.example"),
            ("https://mara:pass@git.example/a\nask me@git.example", "https://git.example/a\nask me@git.example"),
            ("git@git.example:a/b", "git@git.example:a/b"),
        ] {
            assert_eq!(without_secrets(text), wanted);
        }
    }

    #[test]
    fn tokens_are_hidden_wherever_they_stand() {
        for (text, wanted) in [
            ("remote: ghp_0123456789abcdef is over", "remote: *** is over"),
            ("(glpat-0123456789_x)", "(***)"),
            ("Authorization: Bearer abc.def-1\nnext", "Authorization: Bearer ***\nnext"),
            ("authorization: basic bWFyYTpwYXNz", "authorization: basic ***"),
            ("/api?access_token=abc&x=1", "/api?access_token=***&x=1"),
            ("ghp_ short", "ghp_ short"),
            ("a branch COMBATBBxxxxxxxxxxxx", "a branch COMBATBBxxxxxxxxxxxx"),
        ] {
            assert_eq!(without_secrets(text), wanted);
        }
    }

    proptest! {
        #[test]
        fn a_password_never_stays(before in "[ a-z:/@'é]{0,12}", name in "[a-z]{0,6}", password in "[A-Z0-9:/@%'\"<> ]{8,16}", after in "[ a-z/@']{0,12}") {
            // Letters in it, so that it can't be a port.
            let password = format!("Q{password}Q");
            let text = format!("{before} https://{name}:{password}@git.example/{after}");
            prop_assert!(!without_secrets(&text).contains(&password), "{}", without_secrets(&text));
        }

        #[test]
        fn nothing_breaks_it(text in ".{0,60}") {
            let _ = without_secrets(&text);
        }
    }
}
