//! What a service says when it refuses something, made fit to be shown.

use serde_json::Value;

/// The most characters of a service's own words that are shown.
const LONGEST: usize = 300;
/// How the tokens of the services begin: GitHub's, GitLab's, Atlassian's.
const TOKENS: [&str; 11] = ["gho_", "ghp_", "ghu_", "ghs_", "ghr_", "github_pat_", "glpat-", "gloas-", "ATBB", "ATATT", "BBDC-"];
const HIDDEN: &str = "[hidden]";

/// The words in the body of a refusal, in the form of any of the services. None if there are none, as in a page of a proxy.
pub(crate) fn words(body: &[u8]) -> Option<String> {
    let value: Value = serde_json::from_slice(body).ok()?;
    let mut said = Vec::new();
    // GitHub: `message` and `errors[].message`; GitLab: `message`, which may be a text, a list or lists by field, or `error` and
    // `error_description`; Bitbucket: `error.message` and `error.detail`; Data Center: `errors[].message`.
    for key in ["message", "error_description", "error", "errors", "detail"] {
        if let Some(inner) = value.get(key) {
            collect(inner, None, &mut said, 0);
        }
    }
    said.retain(|words| !words.trim().is_empty());
    let mut each: Vec<String> = Vec::new();
    for words in said {
        if !each.contains(&words) {
            each.push(words);
        }
    }
    (!each.is_empty()).then(|| each.join(" "))
}

fn collect(value: &Value, field: Option<&str>, said: &mut Vec<String>, depth: usize) {
    if depth > 4 || said.len() > 8 {
        return;
    }
    match value {
        // "has already been taken" says nothing without the name of the field.
        Value::String(text) => said.push(field.map_or_else(|| text.clone(), |field| format!("{field} {text}"))),
        Value::Array(list) => list.iter().for_each(|inner| collect(inner, field, said, depth + 1)),
        Value::Object(map) => {
            let own: Vec<&Value> = ["message", "detail"].iter().filter_map(|key| map.get(*key)).collect();
            if own.is_empty() {
                // GitLab's lists by field. Others have more than words in it.
                map.iter().filter(|(_, inner)| inner.is_array()).for_each(|(name, inner)| collect(inner, Some(name), said, depth + 1));
            } else {
                for inner in own {
                    collect(inner, None, said, depth + 1);
                }
            }
        }
        _ => {}
    }
}

/// Words of a stranger as one short line: without anything that could be a token, control characters, or marks that turn the direction of
/// text around. `secret` is the token that was sent.
pub(crate) fn cleaned(words: &str, secret: Option<&str>) -> String {
    // First of all: one of them inside a token would hide it from what looks for tokens.
    let mut words: String = words.chars().filter(|&c| !is_invisible(c)).collect();
    if let Some(secret) = secret.filter(|secret| !secret.is_empty()) {
        words = words.replace(secret, HIDDEN);
    }
    let words = without_tokens(&without_sign_ins(&words));
    let mut out = String::new();
    let mut count = 0;
    for c in words.chars() {
        let c = if c.is_whitespace() || c.is_control() { ' ' } else { c };
        if c == ' ' && (out.is_empty() || out.ends_with(' ')) {
            continue;
        }
        if count == LONGEST {
            out.truncate(out.trim_end().len());
            out.push('…');
            return out;
        }
        out.push(c);
        count += 1;
    }
    out.truncate(out.trim_end().len());
    out
}

/// Zero-width characters, and those that change the direction of text.
fn is_invisible(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{e0000}'..='\u{e007f}')
}

/// Hides `name:password@` in addresses.
fn without_sign_ins(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("://") {
        let (before, after) = rest.split_at(at + 3);
        out.push_str(before);
        let end = after.find(|c: char| c == '/' || c.is_whitespace()).unwrap_or(after.len());
        rest = match after[..end].rfind('@') {
            Some(at) => {
                out.push_str(HIDDEN);
                &after[at..]
            }
            None => after,
        };
    }
    out + rest
}

/// Hides words that begin like a token.
fn without_tokens(text: &str) -> String {
    let is_part = |c: char| c.is_ascii_alphanumeric() || "_-=".contains(c);
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(is_part) {
        out.push_str(&rest[..start]);
        let word = &rest[start..];
        let end = word.find(|c: char| !is_part(c)).unwrap_or(word.len());
        let word = &word[..end];
        out.push_str(if TOKENS.iter().any(|token| word.starts_with(token) && word.len() > token.len() + 8) { HIDDEN } else { word });
        rest = &rest[start + end..];
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn the_words_of_every_service_are_found() {
        for (body, wanted) in [
            // docs.github.com/en/rest/using-the-rest-api/troubleshooting-the-rest-api
            (r#"{"message":"Not Found","documentation_url":"https://docs.github.com/rest"}"#, Some("Not Found")),
            (
                r#"{"message":"Repository creation failed.","errors":[{"resource":"Repository","code":"custom","field":"name","message":"name already exists on this account"}]}"#,
                Some("Repository creation failed. name already exists on this account"),
            ),
            // docs.gitlab.com/api/rest/troubleshooting
            (r#"{"message":"400 (Bad request) \"title\" not given"}"#, Some("400 (Bad request) \"title\" not given")),
            (
                r#"{"message":{"name":["has already been taken"],"path":["has already been taken"]}}"#,
                Some("name has already been taken path has already been taken"),
            ),
            (r#"{"error":"invalid_token","error_description":"Token was revoked."}"#, Some("Token was revoked. invalid_token")),
            // developer.atlassian.com/cloud/bitbucket/rest/intro, "Standardized error responses"
            (
                r#"{"type":"error","error":{"message":"Bad request","detail":"You must specify a valid source branch.","fields":{"src":["This field is required."]}}}"#,
                Some("Bad request You must specify a valid source branch."),
            ),
            // developer.atlassian.com/server/bitbucket/rest, "Errors & Validation"
            (
                r#"{"errors":[{"context":null,"message":"A detailed error message.","exceptionName":null}]}"#,
                Some("A detailed error message."),
            ),
            ("<html>Bad gateway</html>", None),
            ("{}", None),
            ("[]", None),
            ("{\"message\":\" \"}", None),
            ("", None),
        ] {
            assert_eq!(words(body.as_bytes()).as_deref(), wanted, "{body}");
        }
    }

    #[test]
    fn nothing_secret_is_shown() {
        for (text, wanted) in [
            ("bad token first-access here", "bad token [hidden] here"),
            ("bad gho_16C7e42F292c6912E7710c838347Ae178B4a.", "bad [hidden]."),
            ("fetch https://x-token-auth:abc@bitbucket.org/a/b failed", "fetch https://[hidden]@bitbucket.org/a/b failed"),
            ("see https://git.example/a and glpat-ABCDEFGH123456", "see https://git.example/a and [hidden]"),
            ("mail a@b.example about gho_", "mail a@b.example about gho_"),
            ("bad gh\u{200b}o_16C7e42F292c6912E7710c838347Ae178B4a and first-\u{ad}access", "bad [hidden] and [hidden]"),
        ] {
            assert_eq!(cleaned(text, Some("first-access")), wanted);
        }
    }

    #[test]
    fn words_become_one_short_line() {
        assert_eq!(cleaned(" one\r\n\ttwo\u{202e}\u{200b} \u{1b}[31mthree ", None), "one two [31mthree");
        let long = cleaned(&"é ".repeat(1000), None);
        assert_eq!(long.chars().count(), LONGEST);
        assert!(long.ends_with("é…"));
        assert_eq!(cleaned("\u{feff}\n", None), "");
    }

    proptest! {
        #[test]
        fn a_token_never_comes_through(before in "\\PC{0,20}", token in "[a-zA-Z0-9]{20}", after in "\\PC{0,20}") {
            let text = format!("{before}{token}{after}");
            prop_assert!(!cleaned(&text, Some(&token)).contains(&token));
        }

        #[test]
        fn nothing_makes_it_fall(body in "\\PC{0,200}") {
            let _ = words(body.as_bytes());
            prop_assert!(cleaned(&body, None).chars().count() <= LONGEST + 1);
        }
    }
}
