//! What one account was given: its tokens, how long they last, and how they are kept in the credential store.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use secrecy::{ExposeSecret as _, SecretString, zeroize::Zeroizing};
use serde::{Deserialize, Serialize};

use crate::{Client, Token, oauth::Fresh};

/// A token is renewed this long before its end, so that none ends on the way.
const EARLY: Duration = Duration::from_mins(5);
/// How much later than possible an end may seem before the clock is taken to have been set back.
const DRIFT: Duration = Duration::from_mins(1);
/// The form of what is stored.
const VERSION: u32 = 1;

/// The tokens of one account.
#[derive(Debug, Clone)]
pub(crate) struct Grant {
    /// The account's name in addresses, which `git` is told at some services.
    pub(crate) login: String,
    pub(crate) access: Token,
    pub(crate) refresh: Option<Token>,
    /// End and whole life of `access`. None: it lasts until it is taken back.
    pub(crate) ends: Option<(SystemTime, Duration)>,
    /// Whose application the tokens belong to: no other can renew them.
    pub(crate) client: Client,
    /// Where the browser came back to, which some services compare when a token is renewed.
    pub(crate) redirect: Option<String>,
    /// The service did not take `access` before its end.
    pub(crate) is_refused: bool,
}

impl Grant {
    pub(crate) fn new(login: String, fresh: Fresh, client: Client, redirect: Option<String>) -> Self {
        let ends = ends(&fresh);
        Self { login, access: fresh.access, refresh: fresh.refresh, ends, client, redirect, is_refused: false }
    }

    /// The same account with new tokens. A service that sends no new refresh token leaves the old one good.
    pub(crate) fn renewed(&self, fresh: Fresh) -> Self {
        let ends = ends(&fresh);
        let refresh = fresh.refresh.or_else(|| self.refresh.clone());
        Self { access: fresh.access, refresh, ends, is_refused: false, ..self.clone() }
    }

    /// All of its tokens, the longer lasting first.
    pub(crate) fn tokens(&self) -> Vec<&Token> {
        self.refresh.iter().chain([&self.access]).collect()
    }

    /// Whether any token of it is one of the other's.
    pub(crate) fn shares_with(&self, other: &Self) -> bool {
        self.tokens().iter().any(|one| other.tokens().iter().any(|two| one.is_same(two)))
    }

    /// Whether the token is good for a while longer.
    pub(crate) fn is_fresh(&self, now: SystemTime) -> bool {
        // Of a short life a fifth, or a token of a few minutes would be renewed at every question.
        self.lasts(now, |life| EARLY.min(life / 5))
    }

    /// Whether the token is good at this moment.
    pub(crate) fn is_alive(&self, now: SystemTime) -> bool {
        self.lasts(now, |_| Duration::ZERO)
    }

    fn lasts(&self, now: SystemTime, margin: impl Fn(Duration) -> Duration) -> bool {
        if self.is_refused {
            return false;
        }
        let Some((end, life)) = self.ends else { return true };
        // Nothing left: over. More left than it ever had: the clock was set back, and the token may be long over.
        end.duration_since(now).is_ok_and(|left| left > margin(life) && left <= life.saturating_add(DRIFT))
    }

    /// For the credential store.
    pub(crate) fn to_stored(&self) -> SecretString {
        let seconds = |time: SystemTime| time.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        let stored = Stored {
            version: VERSION,
            login: &self.login,
            access: self.access.expose(),
            refresh: self.refresh.as_ref().map(Token::expose),
            ends: self.ends.map(|(end, _)| seconds(end)),
            life: self.ends.map(|(_, life)| life.as_secs()),
            client: self.client.id(),
            client_secret: self.client.secret(),
            redirect: self.redirect.as_deref(),
        };
        // Twice the room it needs, so that it never moves and leaves a copy behind.
        let long = self.access.expose().len() + self.refresh.as_ref().map_or(0, |token| token.expose().len()) + self.login.len();
        let mut text = Zeroizing::new(Vec::with_capacity(2 * long + 4096));
        // Text and numbers always become JSON, and writing to memory does not fail.
        if serde_json::to_writer(&mut *text, &stored).is_err() {
            tracing::error!("a sign-in could not be written down");
        }
        SecretString::from(String::from_utf8_lossy(&text).into_owned())
    }

    /// From the credential store. None if it is not of ours.
    pub(crate) fn from_stored(text: &SecretString) -> Option<Self> {
        let kept: Kept = serde_json::from_str(text.expose_secret()).ok()?;
        if kept.version != VERSION {
            return None;
        }
        let client = Client::new(&kept.client).ok()?;
        let client = match kept.client_secret {
            Some(secret) => client.with_secret(&SecretString::from(secret)).ok()?,
            None => client,
        };
        let ends = match (kept.ends, kept.life) {
            (Some(end), Some(life)) => Some((UNIX_EPOCH.checked_add(Duration::from_secs(end))?, Duration::from_secs(life))),
            (None, None) => None,
            _ => return None,
        };
        let refresh = match kept.refresh {
            Some(text) => Some(Token::new(text)?),
            None => None,
        };
        let is_plain = !kept.login.is_empty() && !kept.login.chars().any(char::is_control);
        is_plain.then_some(Self {
            login: kept.login,
            access: Token::new(kept.access)?,
            refresh,
            ends,
            client,
            redirect: kept.redirect,
            is_refused: false,
        })
    }
}

fn ends(fresh: &Fresh) -> Option<(SystemTime, Duration)> {
    let life = fresh.lifetime?;
    // A life longer than the clock can count has no end.
    fresh.asked.checked_add(life).map(|end| (end, life))
}

/// What is written.
#[derive(Serialize)]
struct Stored<'a> {
    version: u32,
    login: &'a str,
    access: &'a str,
    refresh: Option<&'a str>,
    ends: Option<u64>,
    life: Option<u64>,
    client: &'a str,
    client_secret: Option<&'a str>,
    redirect: Option<&'a str>,
}

/// What is read. No `Debug`: it holds the tokens.
#[derive(Deserialize)]
struct Kept {
    version: u32,
    login: String,
    access: String,
    refresh: Option<String>,
    ends: Option<u64>,
    life: Option<u64>,
    client: String,
    client_secret: Option<String>,
    redirect: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grant(ends: Option<(SystemTime, Duration)>) -> Grant {
        Grant {
            login: "alexmoreau".to_owned(),
            access: Token::new("the-access".to_owned()).unwrap(),
            refresh: Token::new("the-refresh".to_owned()),
            ends,
            client: Client::new("the-id").unwrap().with_secret(&SecretString::from("the-client-secret".to_owned())).unwrap(),
            redirect: Some("http://127.0.0.1:28417/callback".to_owned()),
            is_refused: false,
        }
    }

    fn minutes(count: u64) -> Duration {
        Duration::from_mins(count)
    }

    #[test]
    fn a_token_is_renewed_before_its_end() {
        let start = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let token = grant(Some((start + minutes(60), minutes(60))));
        for (after, fresh, alive) in [(0, true, true), (54, true, true), (55, false, true), (59, false, true), (60, false, false)] {
            assert_eq!(token.is_fresh(start + minutes(after)), fresh, "{after}");
            assert_eq!(token.is_alive(start + minutes(after)), alive, "{after}");
        }
        // Five minutes of life: a fifth is left, not all of it.
        let short = grant(Some((start + minutes(5), minutes(5))));
        assert!(short.is_fresh(start));
        assert!(!short.is_fresh(start + minutes(4)));
        let endless = grant(None);
        assert!(endless.is_fresh(start + minutes(10_000_000)));
    }

    #[test]
    fn a_clock_set_back_makes_nothing_fresh() {
        let start = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let token = grant(Some((start + minutes(60), minutes(60))));
        assert!(token.is_fresh(start - Duration::from_secs(30)));
        assert!(!token.is_fresh(start - minutes(2)));
        assert!(!token.is_alive(start - minutes(600)));
    }

    #[test]
    fn a_refused_token_is_neither() {
        let mut token = grant(None);
        token.is_refused = true;
        assert!(!token.is_fresh(SystemTime::now()));
        assert!(!token.is_alive(SystemTime::now()));
    }

    #[test]
    fn it_survives_the_store() {
        let start = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        for ends in [None, Some((start, minutes(120)))] {
            let before = grant(ends);
            let after = Grant::from_stored(&before.to_stored()).unwrap();
            assert_eq!(after.login, before.login);
            assert!(after.access.is_same(&before.access));
            assert_eq!(after.refresh.unwrap().expose(), "the-refresh");
            assert_eq!(after.ends, before.ends);
            assert_eq!(after.client.id(), "the-id");
            assert_eq!(after.client.secret(), Some("the-client-secret"));
            assert_eq!(after.redirect, before.redirect);
            assert!(!after.is_refused);
        }
    }

    #[test]
    fn what_is_not_ours_is_no_sign_in() {
        let good = grant(None).to_stored().expose_secret().to_owned();
        for text in [
            String::new(),
            "a password".to_owned(),
            "{}".to_owned(),
            good.replace("\"version\":1", "\"version\":2"),
            good.replace("the-access", "the access"),
            good.replace("the-refresh", "the\\nrefresh"),
            good.replace("alexmoreau", "alex\\nhost=evil.example"),
            good.replace("\"life\":null", "\"life\":7"),
        ] {
            assert!(Grant::from_stored(&SecretString::from(text.clone())).is_none(), "{text}");
        }
        // A field of a later version is borne.
        assert!(Grant::from_stored(&SecretString::from(good.replace("{\"version\"", "{\"later\":1,\"version\""))).is_some());
    }

    #[test]
    fn a_refresh_token_stays_until_there_is_a_new_one() {
        let fresh = |refresh: Option<&str>| Fresh {
            access: Token::new("newer".to_owned()).unwrap(),
            refresh: refresh.and_then(|text| Token::new(text.to_owned())),
            lifetime: Some(minutes(60)),
            asked: SystemTime::now(),
        };
        let mut old = grant(None);
        old.is_refused = true;
        let kept = old.renewed(fresh(None));
        assert_eq!((kept.access.expose(), kept.refresh.unwrap().expose()), ("newer", "the-refresh"));
        assert!(!kept.is_refused);
        assert_eq!(old.renewed(fresh(Some("next"))).refresh.unwrap().expose(), "next");
    }

    #[test]
    fn nothing_of_it_shows() {
        let shown = format!("{:?}", grant(None));
        for secret in ["the-access", "the-refresh", "the-client-secret"] {
            assert!(!shown.contains(secret), "{shown}");
        }
    }
}
