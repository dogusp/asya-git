//! GitHub's device flow (RFC 8628): the app shows a short code, the user confirms it in the browser, and we ask until they have.

use std::time::Duration;

use secrecy::{ExposeSecret as _, SecretString};
use serde::Deserialize;
use serde_json::Value;
use tokio::time::Instant;
use url::Url;

use crate::{
    AuthError, Client, Server, Web,
    oauth::{self, Fresh, Refusal, number, word},
};

/// Between two questions if GitHub names no time, in seconds.
const INTERVAL: u64 = 5;
/// What `slow_down` adds to it.
const SLOWER: u64 = 5;
/// The longest interval that is waited.
const LONGEST: u64 = 300;
/// How long a code lasts if GitHub doesn't say, and the most we wait, in seconds.
const LASTS: u64 = 900;

const GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";

/// A code that waits for the user.
pub(crate) struct Device {
    secret: SecretString,
    interval: u64,
    until: Instant,
    /// What the user confirms.
    pub(crate) code: String,
    /// Where.
    pub(crate) address: Url,
}

/// No `Debug`: the device's code is a secret.
#[derive(Deserialize)]
struct Told {
    device_code: Option<String>,
    user_code: Option<String>,
    verification_uri: Option<String>,
    expires_in: Option<Value>,
    interval: Option<Value>,
    error: Option<Value>,
}

impl Device {
    /// Asks for a code.
    pub(crate) async fn begin(web: &Web, server: &Server, client: &Client, scopes: &[&str]) -> Result<Self, AuthError> {
        let addresses = web.addresses(server);
        let scope = scopes.join(" ");
        let answer = web.post_form(&addresses.device_code(), None, &[("client_id", client.id()), ("scope", &scope)]).await?;
        if let Some(trouble) = answer.trouble() {
            return Err(trouble);
        }
        let told: Told = answer.json().ok_or(AuthError::Unexpected("no JSON in answer to the question for a code"))?;
        if let Some(error) = told.error {
            return Err(AuthError::Refused(word(error.as_str().unwrap_or_default())));
        }
        let (Some(secret), Some(code), Some(address)) = (told.device_code, told.user_code, told.verification_uri) else {
            return Err(AuthError::Unexpected("no code"));
        };
        let secret = SecretString::from(secret);
        if code.is_empty() || code.len() > 32 || !code.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-') {
            return Err(AuthError::Unexpected("a code that nobody can type"));
        }
        // The browser is opened there, so it has to be the server's own page and no other.
        let address = Url::parse(&address).ok().filter(|address| {
            Url::parse(addresses.web()).is_ok_and(|own| own.origin() == address.origin())
                && address.username().is_empty()
                && address.password().is_none()
        });
        let address = address.ok_or(AuthError::Unexpected("an address for the code at another server"))?;
        let lasts = number(told.expires_in.as_ref()).unwrap_or(LASTS).min(LASTS);
        let interval = number(told.interval.as_ref()).unwrap_or(INTERVAL).clamp(1, LONGEST);
        Ok(Self { secret, interval, until: Instant::now() + web.seconds(lasts), code, address })
    }

    /// Asks until the user has answered in the browser or the code has ended.
    pub(crate) async fn wait(self, web: &Web, server: &Server, client: &Client) -> Result<Fresh, AuthError> {
        let mut interval = self.interval;
        let fields = [("grant_type", GRANT), ("device_code", self.secret.expose_secret())];
        loop {
            let next = Instant::now() + web.seconds(interval);
            if next >= self.until {
                tokio::time::sleep_until(self.until).await;
                return Err(AuthError::Expired);
            }
            tokio::time::sleep_until(next).await;
            match oauth::ask(web, server, client, &fields).await {
                Ok(fresh) => return Ok(fresh),
                Err(refusal) => interval = after(refusal, interval)?,
            }
        }
    }
}

/// The interval after this answer, or why it is over.
fn after(refusal: Refusal, interval: u64) -> Result<u64, AuthError> {
    let slower = interval + SLOWER;
    let next = match refusal {
        Refusal::Word { ref code, .. } if code == "authorization_pending" => interval,
        Refusal::Word { ref code, interval: told } if code == "slow_down" => told.unwrap_or(0).max(slower),
        // A lost connection or a server in trouble doesn't end it: the user is in the middle of it, in the browser.
        Refusal::Other(AuthError::Offline | AuthError::Trouble(_)) => slower,
        Refusal::Other(AuthError::Wait(time)) => time.unwrap_or(Duration::ZERO).as_secs().max(slower),
        over => return Err(over.into()),
    };
    Ok(next.min(LONGEST))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(code: &str, interval: Option<u64>) -> Refusal {
        Refusal::Word { code: code.to_owned(), interval }
    }

    #[test]
    fn the_pace_is_the_one_the_service_wants() {
        assert_eq!(after(word("authorization_pending", None), 5), Ok(5));
        assert_eq!(after(word("slow_down", None), 5), Ok(10));
        assert_eq!(after(word("slow_down", Some(12)), 5), Ok(12));
        assert_eq!(after(word("slow_down", Some(1)), 5), Ok(10));
        assert_eq!(after(word("slow_down", Some(u64::MAX)), 5), Ok(LONGEST));
        assert_eq!(after(Refusal::Other(AuthError::Offline), 5), Ok(10));
        assert_eq!(after(Refusal::Other(AuthError::Trouble(502)), 5), Ok(10));
        assert_eq!(after(Refusal::Other(AuthError::Wait(Some(Duration::from_secs(40)))), 5), Ok(40));
        assert_eq!(after(Refusal::Other(AuthError::Wait(None)), 5), Ok(10));
    }

    #[test]
    fn what_ends_it_ends_it() {
        assert_eq!(after(word("access_denied", None), 5), Err(AuthError::Denied));
        assert_eq!(after(word("expired_token", None), 5), Err(AuthError::Expired));
        assert_eq!(after(word("incorrect_device_code", None), 5), Err(AuthError::Refused("incorrect_device_code".to_owned())));
        assert_eq!(after(Refusal::Other(AuthError::Certificate), 5), Err(AuthError::Certificate));
    }
}
