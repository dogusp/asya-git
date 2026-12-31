//! What the services share: how a code or an old token becomes a new one, and how one is taken back.

use std::time::{Duration, SystemTime};

use asya_for_git_model::ServiceKind;
use serde::Deserialize;
use serde_json::Value;

use crate::{AuthError, Client, Server, Token, Web, grant::Grant, web::Answer};

/// Tokens as they came.
#[derive(Debug)]
pub(crate) struct Fresh {
    pub(crate) access: Token,
    pub(crate) refresh: Option<Token>,
    /// How long the access token lasts. None: until it is taken back.
    pub(crate) lifetime: Option<Duration>,
    /// When we asked, by the clock of this computer: a token never ends later than this and its lifetime.
    pub(crate) asked: SystemTime,
}

/// Why there are none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// The service said why, in a word of OAuth.
    Word {
        /// Such as `invalid_grant`.
        code: String,
        /// Seconds between questions, which GitHub adds to `slow_down`.
        interval: Option<u64>,
    },
    /// It never came to that.
    Other(AuthError),
}

impl Refusal {
    /// Whether it says for good that the old token or the application counts no longer.
    pub(crate) fn is_final(&self) -> bool {
        matches!(self, Self::Word { code, .. } if [
            "invalid_grant",
            "invalid_client",
            "invalid_token",
            "unauthorized_client",
            "access_denied",
            // GitHub's own.
            "bad_refresh_token",
            "incorrect_client_credentials",
        ]
        .contains(&code.as_str()))
    }
}

impl From<Refusal> for AuthError {
    fn from(refusal: Refusal) -> Self {
        match refusal {
            Refusal::Word { code, .. } => match code.as_str() {
                "access_denied" => Self::Denied,
                "expired_token" => Self::Expired,
                _ => Self::Refused(code),
            },
            Refusal::Other(error) => error,
        }
    }
}

/// No `Debug`: it holds the tokens.
#[derive(Deserialize)]
struct Told {
    access_token: Option<String>,
    refresh_token: Option<String>,
    token_type: Option<String>,
    expires_in: Option<Value>,
    error: Option<Value>,
    interval: Option<Value>,
}

/// A number that some servers write as text.
pub(crate) fn number(value: Option<&Value>) -> Option<u64> {
    let value = value?;
    value.as_u64().or_else(|| value.as_str()?.trim().parse().ok())
}

/// A word of OAuth from a stranger, fit to be shown and logged.
pub(crate) fn word(text: &str) -> String {
    let good = !text.is_empty() && text.len() <= 64 && text.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    if good { text.to_owned() } else { "unknown".to_owned() }
}

/// Reads the answer to a token request. GitHub answers 200 with an error in it, so the body counts more than the status.
fn read(answer: &Answer, asked: SystemTime) -> Result<Fresh, Refusal> {
    if let Some(trouble) = answer.trouble() {
        return Err(Refusal::Other(trouble));
    }
    let unexpected = |what| Refusal::Other(AuthError::Unexpected(what));
    let told: Told = answer.json().ok_or_else(|| unexpected("no JSON in answer to a token request"))?;
    if let Some(error) = &told.error {
        return Err(Refusal::Word { code: word(error.as_str().unwrap_or_default()), interval: number(told.interval.as_ref()) });
    }
    if !answer.is_success() {
        return Err(unexpected("a refusal without a reason"));
    }
    let access = told.access_token.and_then(Token::new).ok_or_else(|| unexpected("no token"))?;
    if told.token_type.is_some_and(|kind| !kind.eq_ignore_ascii_case("bearer")) {
        return Err(unexpected("a token of an unknown type"));
    }
    let refresh = match told.refresh_token.filter(|text| !text.is_empty()) {
        Some(text) => Some(Token::new(text).ok_or_else(|| unexpected("a refresh token that can't be one"))?),
        None => None,
    };
    Ok(Fresh { access, refresh, lifetime: number(told.expires_in.as_ref()).map(Duration::from_secs), asked })
}

/// Asks for tokens with `fields`, and shows the application the way each service wants it.
pub(crate) async fn ask(web: &Web, server: &Server, client: &Client, fields: &[(&str, &str)]) -> Result<Fresh, Refusal> {
    let mut fields = fields.to_vec();
    let secret = client.secret();
    // Bitbucket wants both in the header. Data Center shows them in the address, where every log on the way would keep them; it reads the form
    // just as well, which Git Credential Manager relies on.
    let basic = match (server.kind(), secret) {
        (ServiceKind::Bitbucket, Some(secret)) => Some((client.id(), secret)),
        _ => {
            fields.push(("client_id", client.id()));
            fields.extend(secret.map(|secret| ("client_secret", secret)));
            None
        }
    };
    let asked = SystemTime::now();
    let answer = web.post_form(&web.addresses(server).token(), basic, &fields).await.map_err(Refusal::Other)?;
    read(&answer, asked)
}

/// New tokens for an old refresh token. `redirect` is the address of the sign-in, which GitLab and Data Center compare.
pub(crate) async fn renew(web: &Web, server: &Server, client: &Client, refresh: &Token, redirect: Option<&str>) -> Result<Fresh, Refusal> {
    let mut fields = vec![("grant_type", "refresh_token"), ("refresh_token", refresh.expose())];
    if matches!(server.kind(), ServiceKind::GitLab | ServiceKind::BitbucketDataCenter) {
        fields.extend(redirect.map(|redirect| ("redirect_uri", redirect)));
    }
    ask(web, server, client, &fields).await
}

/// Takes the tokens back at the service. None if it offers no way that needs nothing but them.
pub(crate) async fn revoke(web: &Web, server: &Server, client: &Client, tokens: &[&Token]) -> Option<Result<(), AuthError>> {
    match server.kind() {
        ServiceKind::GitLab => {
            let address = format!("{}/oauth/revoke", web.addresses(server).web());
            let mut result = Ok(());
            for token in tokens {
                let mut fields = vec![("client_id", client.id()), ("token", token.expose())];
                fields.extend(client.secret().map(|secret| ("client_secret", secret)));
                // Each is tried, whatever became of the one before.
                let one = web.post_form(&address, None, &fields).await.and_then(|answer| taken_back(&answer));
                result = result.and(one);
            }
            Some(result)
        }
        // GitHub's way for an application needs a secret, which we don't have. Its other one, `/credentials/revoke`, is for tokens that leaked: GitHub
        // writes the user a warning, which signing out must not cause. The user takes the permission back at GitHub's own page.
        ServiceKind::GitHub | ServiceKind::Bitbucket | ServiceKind::BitbucketDataCenter => None,
    }
}

/// Takes back tokens that nobody will use, without anybody waiting for it. Best effort: they end by themselves as well.
pub(crate) fn give_back(web: &Web, server: &Server, grant: Grant) {
    // Where there is no runtime any more, nothing can be sent.
    let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
    let (with, server) = (web.clone(), server.clone());
    web.tasks().spawn_on(
        async move {
            if let Some(Err(error)) = revoke(&with, &server, &grant.client, &grant.tokens()).await {
                tracing::warn!(%error, "the service did not take back a token nobody uses");
            }
        },
        &runtime,
    );
}

fn taken_back(answer: &Answer) -> Result<(), AuthError> {
    match answer.trouble() {
        Some(trouble) => Err(trouble),
        None if answer.is_success() => Ok(()),
        None => Err(AuthError::Unexpected("the token was not taken back")),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn numbers_come_as_numbers_or_text() {
        assert_eq!(number(Some(&json!(7200))), Some(7200));
        assert_eq!(number(Some(&json!("7200"))), Some(7200));
        for value in [json!(null), json!(-1), json!("soon"), json!(1.5), json!([])] {
            assert_eq!(number(Some(&value)), None, "{value}");
        }
        assert_eq!(number(None), None);
    }

    #[test]
    fn only_words_of_oauth_are_repeated() {
        assert_eq!(word("invalid_grant"), "invalid_grant");
        for text in ["", "Has Spaces", "<script>", "a\nb", &"a".repeat(65)] {
            assert_eq!(word(text), "unknown", "{text:?}");
        }
    }

    #[test]
    fn a_refusal_is_final_only_when_it_says_so() {
        let word = |code: &str| Refusal::Word { code: code.to_owned(), interval: None };
        assert!(word("invalid_grant").is_final());
        assert!(word("bad_refresh_token").is_final());
        assert!(!word("temporarily_unavailable").is_final());
        assert!(!word("unknown").is_final());
        assert!(!Refusal::Other(AuthError::Offline).is_final());
        assert_eq!(AuthError::from(word("access_denied")), AuthError::Denied);
        assert_eq!(AuthError::from(word("expired_token")), AuthError::Expired);
        assert_eq!(AuthError::from(word("device_flow_disabled")), AuthError::Refused("device_flow_disabled".to_owned()));
    }
}
