//! Reads what the browser brings back: the only text of a sign-in that any program on this computer, and any web page, can send us.

use secrecy::SecretString;
use url::form_urlencoded;

use crate::{oauth::word, pkce::State};

/// What one sign-in waits for.
pub(crate) struct Expected {
    /// The path that belongs to its server.
    pub(crate) path: String,
    pub(crate) state: State,
    /// What its server calls itself: `https://git.example`.
    pub(crate) issuer: String,
}

/// The answer to our sign-in.
pub(crate) enum Answer {
    /// The code that becomes a token.
    Code(SecretString),
    /// It was refused: the service's word for why.
    Refused(String),
    /// It names another server as the one that gave it (RFC 9207).
    OtherServer,
}

/// Not an answer to our sign-in. The listener goes on waiting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ignored {
    /// Another path, such as the browser's question for an icon.
    OtherPath,
    /// Without our `state`: somebody else's answer.
    NotOurs,
    /// Ours, but something is missing or there twice.
    Unreadable,
}

/// Reads path and query of a request.
pub(crate) fn read(path: &str, query: Option<&str>, expected: &Expected) -> Result<Answer, Ignored> {
    if path != expected.path {
        return Err(Ignored::OtherPath);
    }
    let (mut given, mut code, mut error, mut issuer) = (None, None, None, None);
    for (name, value) in form_urlencoded::parse(query.unwrap_or_default().as_bytes()) {
        let place = match name.as_ref() {
            "state" => &mut given,
            "code" => &mut code,
            "error" => &mut error,
            "iss" => &mut issuer,
            // `error_description` and whatever a service adds.
            _ => continue,
        };
        if place.replace(value).is_some() {
            return Err(Ignored::Unreadable);
        }
    }
    if !given.is_some_and(|given| expected.state.is(&given)) {
        return Err(Ignored::NotOurs);
    }
    // Not every server names itself; one that does is taken at its word.
    if issuer.is_some_and(|issuer| issuer.trim_end_matches('/') != expected.issuer) {
        return Ok(Answer::OtherServer);
    }
    match (code, error) {
        (Some(code), None) if !code.is_empty() && code.len() <= 4096 && code.bytes().all(|byte| byte.is_ascii_graphic()) => {
            Ok(Answer::Code(SecretString::from(code.into_owned())))
        }
        (None, Some(error)) => Ok(Answer::Refused(word(&error))),
        _ => Err(Ignored::Unreadable),
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use secrecy::ExposeSecret as _;

    use super::*;

    fn expected(state: &str) -> Expected {
        Expected { path: "/callback".to_owned(), state: State::of(state), issuer: "https://git.example".to_owned() }
    }

    fn told(query: &str) -> Result<Result<String, String>, Ignored> {
        read("/callback", Some(query), &expected("the-state")).map(|answer| match answer {
            Answer::Code(code) => Ok(code.expose_secret().to_owned()),
            Answer::Refused(word) => Err(word),
            Answer::OtherServer => Err("another server".to_owned()),
        })
    }

    #[test]
    fn a_code_or_a_refusal_is_read() {
        assert_eq!(told("code=abc&state=the-state"), Ok(Ok("abc".to_owned())));
        assert_eq!(told("state=the%2Dstate&code=a%2Fb&iss=https%3A%2F%2Fgit.example"), Ok(Ok("a/b".to_owned())));
        assert_eq!(told("error=access_denied&error_description=No+way&state=the-state"), Ok(Err("access_denied".to_owned())));
        assert_eq!(told("state=the-state&code=a&iss=https%3A%2F%2Fgit.example%2F"), Ok(Ok("a".to_owned())));
        assert_eq!(told("error=%3Cb%3E&state=the-state"), Ok(Err("unknown".to_owned())));
    }

    #[test]
    fn the_answer_of_another_server_is_refused() {
        for issuer in [
            "https%3A%2F%2Fgitlab.com",
            "https%3A%2F%2Fgit.example.evil.example",
            "https%3A%2F%2Fgit.example%2Fother",
            "http%3A%2F%2Fgit.example",
            "",
        ] {
            assert_eq!(told(&format!("code=a&state=the-state&iss={issuer}")), Ok(Err("another server".to_owned())), "{issuer:?}");
        }
        assert_eq!(told("code=a&state=the-state&iss=https%3A%2F%2Fgit.example&iss=x"), Err(Ignored::Unreadable));
        assert_eq!(told("code=a&state=another&iss=https%3A%2F%2Fgitlab.com"), Err(Ignored::NotOurs));
    }

    #[test]
    fn everything_else_changes_nothing() {
        for (query, why) in [
            ("", Ignored::NotOurs),
            ("code=abc", Ignored::NotOurs),
            ("code=abc&state=", Ignored::NotOurs),
            ("code=abc&state=another", Ignored::NotOurs),
            ("error=access_denied&state=another", Ignored::NotOurs),
            ("state=the-state", Ignored::Unreadable),
            ("code=&state=the-state", Ignored::Unreadable),
            ("code=a%20b&state=the-state", Ignored::Unreadable),
            ("code=a%0Ab&state=the-state", Ignored::Unreadable),
            ("code=%FF&state=the-state", Ignored::Unreadable),
            ("code=a&code=b&state=the-state", Ignored::Unreadable),
            ("code=a&state=the-state&state=the-state", Ignored::Unreadable),
            ("code=a&error=access_denied&state=the-state", Ignored::Unreadable),
        ] {
            assert_eq!(told(query), Err(why), "{query:?}");
        }
        let state = expected("the-state");
        let own = Expected { path: "/server/git.example/callback".to_owned(), ..expected("the-state") };
        assert!(matches!(read("/callback", Some("code=a&state=the-state"), &own), Err(Ignored::OtherPath)));
        assert!(matches!(read("/favicon.ico", None, &state), Err(Ignored::OtherPath)));
        assert!(matches!(read("/callback/", Some("code=a&state=the-state"), &state), Err(Ignored::OtherPath)));
        assert!(matches!(read("/callback", None, &state), Err(Ignored::NotOurs)));
        let long = format!("code={}&state=the-state", "a".repeat(4097));
        assert_eq!(told(&long), Err(Ignored::Unreadable));
    }

    proptest! {
        #[test]
        fn any_query_is_borne_and_none_without_the_state_counts(query in "[ -~]{0,200}") {
            prop_assume!(!query.contains("state"));
            prop_assert!(told(&query).is_err());
        }

        #[test]
        fn any_text_is_borne(path in ".{0,40}", query in ".{0,200}") {
            // Whatever comes, nothing falls over, and no answer is made of it.
            prop_assert!(read(&path, Some(&query), &expected("a-state-nobody-guesses")).is_err());
        }

        #[test]
        fn every_code_comes_through_whole(code in "[!-~]{1,100}", before in any::<bool>()) {
            let pair = form_urlencoded::Serializer::new(String::new()).append_pair("code", &code).finish();
            let query = if before { format!("state=the-state&{pair}") } else { format!("{pair}&state=the-state") };
            prop_assert_eq!(told(&query), Ok(Ok(code)));
        }
    }
}
